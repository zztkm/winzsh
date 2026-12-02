use std::{ffi::OsString, io, os::windows::ffi::OsStringExt, path::PathBuf, process::Command};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
}

pub fn windows_powershell() -> io::Result<Command> {
    let home = directory()?.join(r"WindowsPowerShell\v1.0");
    let mut command = Command::new(home.join("powershell.exe"));
    // Do not inherit PowerShell 7 or user modules when starting Windows PowerShell.
    command
        .current_dir(&home)
        .env("PSModulePath", home.join("Modules"))
        .args(["-NoLogo", "-NoProfile", "-NonInteractive"]);
    Ok(command)
}

pub fn directory() -> io::Result<PathBuf> {
    let mut buffer = vec![0; 260];
    loop {
        // The buffer is writable for the stated number of UTF-16 code units.
        let len = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) };
        if len == 0 {
            return Err(io::Error::last_os_error());
        }
        let len = len as usize;
        if len < buffer.len() {
            return Ok(PathBuf::from(OsString::from_wide(&buffer[..len])));
        }
        buffer.resize(len, 0);
    }
}
