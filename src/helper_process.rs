//! Bounded stdout capture for automatic interactive helpers (not user commands).
use std::{
    ffi::c_void,
    io::{self, Read},
    mem::size_of_val,
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
        process::{ChildExt, CommandExt},
    },
    process::{Child, ChildStdout, Command, Stdio},
    ptr,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(1);
const OUTPUT_LIMIT: usize = 16 * 1024;
const CREATE_SUSPENDED: u32 = 4;
const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;

// JOBOBJECT_EXTENDED_LIMIT_INFORMATION (Windows SDK, jobapi2.h / winnt.h).
#[repr(C)]
#[derive(Default)]
struct BasicLimits {
    process_time: i64,
    job_time: i64,
    flags: u32,
    min_working_set: usize,
    max_working_set: usize,
    active_processes: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
}

#[repr(C)]
#[derive(Default)]
struct ExtendedLimits {
    basic: BasicLimits,
    io_counters: [u64; 6],
    memory_limits_and_peaks: [usize; 4],
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> RawHandle;
    fn SetInformationJobObject(
        job: RawHandle,
        class: i32,
        info: *const ExtendedLimits,
        size: u32,
    ) -> i32;
    fn AssignProcessToJobObject(job: RawHandle, process: RawHandle) -> i32;
    fn ResumeThread(thread: RawHandle) -> u32;
    fn WaitForSingleObject(handle: RawHandle, milliseconds: u32) -> u32;
    fn PeekNamedPipe(
        pipe: RawHandle,
        buf: *mut c_void,
        len: u32,
        read: *mut u32,
        available: *mut u32,
        left: *mut u32,
    ) -> i32;
}

fn private_job() -> io::Result<OwnedHandle> {
    // No name and no inheritable handle. Dropping our sole handle cleans up
    // the entire helper process tree, including on the success path.
    let raw = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
    if raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    let job = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut limits = ExtendedLimits::default();
    limits.basic.flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // JobObjectExtendedLimitInformation = 9. The structure lives through this call.
    if unsafe { SetInformationJobObject(raw, 9, &limits, size_of_val(&limits) as u32) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(job)
}

// Never read to EOF: a descendant may have inherited the write end. We are
// the only reader, so a read of at most the available bytes cannot block.
fn available(stdout: &ChildStdout) -> io::Result<Option<usize>> {
    let mut count = 0;
    if unsafe {
        PeekNamedPipe(
            stdout.as_raw_handle(),
            ptr::null_mut(),
            0,
            ptr::null_mut(),
            &mut count,
            ptr::null_mut(),
        )
    } != 0
    {
        return Ok(Some(count as usize));
    }
    let err = io::Error::last_os_error();
    if err.kind() == io::ErrorKind::BrokenPipe {
        Ok(None)
    } else {
        Err(err)
    }
}

fn exited(child: &Child, timeout: Duration) -> io::Result<bool> {
    // All waits are at most TIMEOUT; round a sub-millisecond wait up.
    match unsafe { WaitForSingleObject(child.as_raw_handle(), timeout.as_millis().max(1) as u32) } {
        0 => Ok(true),    // WAIT_OBJECT_0
        258 => Ok(false), // WAIT_TIMEOUT
        _ => Err(io::Error::last_os_error()),
    }
}

pub fn capture(mut command: Command) -> Option<Vec<u8>> {
    let job = private_job().ok()?;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_SUSPENDED)
        .spawn()
        .ok()?;
    // Assign *before* running any helper code so even a short-lived helper
    // cannot leave an unowned descendant. Fail closed in a restrictive host job.
    if unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) } == 0 {
        child.kill().ok()?;
        return None;
    }
    if unsafe { ResumeThread(child.main_thread_handle().as_raw_handle()) } == u32::MAX {
        return None;
    }
    let deadline = Instant::now() + TIMEOUT;
    let mut stdout = child.stdout.take()?;
    let mut bytes = Vec::new();
    let mut buf = [0; 4096];
    let mut finished = false;
    loop {
        let left = deadline.checked_duration_since(Instant::now())?;
        match available(&stdout).ok()? {
            None => {
                if !finished && !exited(&child, left).ok()? {
                    return None;
                }
                return child.try_wait().ok()??.success().then_some(bytes);
            }
            Some(0) if finished => return None, // root exited but a writer remains
            Some(0) => finished = exited(&child, left.min(Duration::from_millis(5))).ok()?,
            Some(count) => {
                if count > OUTPUT_LIMIT - bytes.len() {
                    return None;
                }
                let len = count.min(buf.len());
                let n = stdout.read(&mut buf[..len]).ok()?;
                if n == 0 {
                    return None;
                }
                bytes.extend_from_slice(&buf[..n]);
            }
        }
    }
}
