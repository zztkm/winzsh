use std::{
    collections::VecDeque,
    fs::File,
    io::{self, BufRead, BufReader, IsTerminal, Seek, SeekFrom, Write},
    os::windows::io::{AsHandle, AsRawHandle, RawHandle},
};

use super::{Input, Shell, Streams, flags, report};

enum Filter<'a> {
    Cat,
    Head(usize),
    Tail(usize),
    Grep {
        pattern: &'a [u8],
        numbered: bool,
        invert: bool,
        ignore_case: bool,
    },
}

impl<'a> Filter<'a> {
    fn parse(cmd: &str, args: &'a [String]) -> Option<(Self, &'a [String])> {
        match cmd {
            "cat" => Some((Self::Cat, flags(args, "")?.1)),
            "grep" => {
                let (options, args) = flags(args, "Finv")?;
                let (pattern, paths) = args.split_first()?;
                Some((
                    Self::Grep {
                        pattern: pattern.as_bytes(),
                        numbered: options.contains('n'),
                        invert: options.contains('v'),
                        ignore_case: options.contains('i'),
                    },
                    paths,
                ))
            }
            "head" | "tail" => {
                let (count, args) = match args {
                    [n, v, rest @ ..] if n == "-n" && v.bytes().all(|b| b.is_ascii_digit()) => {
                        (v.parse().ok()?, rest)
                    }
                    _ => (10, args),
                };
                let paths = flags(args, "")?.1;
                (paths.len() <= 1).then_some((
                    if cmd == "head" {
                        Self::Head(count)
                    } else {
                        Self::Tail(count)
                    },
                    paths,
                ))
            }
            _ => unreachable!(),
        }
    }

    fn process(
        &self,
        input: &mut dyn BufRead,
        out: &mut dyn Write,
        label: Option<&str>,
    ) -> io::Result<bool> {
        let mut line = Vec::new();
        match *self {
            Self::Cat => {
                io::copy(input, out)?;
            }
            Self::Head(n) => {
                for _ in 0..n {
                    line.clear();
                    if input.read_until(b'\n', &mut line)? == 0 {
                        break;
                    }
                    out.write_all(&line)?;
                }
            }
            Self::Tail(n) if n > 0 => {
                let mut last = VecDeque::new();
                while input.read_until(b'\n', &mut line)? != 0 {
                    let spare = if last.len() == n {
                        last.pop_front().unwrap_or_default()
                    } else {
                        Vec::new()
                    };
                    last.push_back(std::mem::replace(&mut line, spare));
                    line.clear();
                }
                for line in last {
                    out.write_all(&line)?;
                }
            }
            Self::Tail(_) => (),
            Self::Grep {
                pattern,
                numbered,
                invert,
                ignore_case,
            } => {
                let mut selected = false;
                let mut number = 0u64;
                loop {
                    line.clear();
                    if input.read_until(b'\n', &mut line)? == 0 {
                        break;
                    }
                    number += 1;
                    let body = line
                        .strip_suffix(b"\r\n")
                        .or_else(|| line.strip_suffix(b"\n"))
                        .unwrap_or(&line);
                    let found = pattern.is_empty()
                        || body.windows(pattern.len()).any(|part| {
                            if ignore_case {
                                part.eq_ignore_ascii_case(pattern)
                            } else {
                                part == pattern
                            }
                        });
                    if found != invert {
                        selected = true;
                        if let Some(label) = label {
                            write!(out, "{label}:")?;
                        }
                        if numbered {
                            write!(out, "{number}:")?;
                        }
                        out.write_all(&line)?;
                    }
                }
                return Ok(selected);
            }
        }
        Ok(true)
    }
}

// Prevent a regular file from being read while appending to itself. Compare
// volume and file index, not path spelling (also covers stdin and hard links).
#[repr(C)]
#[derive(Default)]
struct ByHandleFileInformation {
    attributes: u32,
    times: [u32; 6],
    volume: u32,
    size: [u32; 2],
    links: u32,
    index: [u32; 2],
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetFileType(handle: RawHandle) -> u32;
    fn GetFileInformationByHandle(handle: RawHandle, info: *mut ByHandleFileInformation) -> i32;
}

fn is_disk(handle: RawHandle) -> bool {
    // SAFETY: the caller borrows the handle from a live stream.
    unsafe { GetFileType(handle) == 1 } // FILE_TYPE_DISK (not a pipe or console)
}

fn file_id(handle: RawHandle) -> Option<(u32, [u32; 2])> {
    if !is_disk(handle) {
        return None;
    }
    let mut info = ByHandleFileInformation::default();
    // SAFETY: info matches BY_HANDLE_FILE_INFORMATION and is writable. The
    // stream owner keeps the borrowed handle open throughout this call.
    let ok = unsafe { GetFileInformationByHandle(handle, &mut info) };
    (ok != 0 && info.index != [0, 0]).then_some((info.volume, info.index))
}

pub(super) fn run(
    shell: &Shell,
    cmd: &str,
    args: &[String],
    streams: &Streams,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let Some((filter, paths)) = Filter::parse(cmd, args) else {
        let usage = match cmd {
            "cat" => "[--] [FILE...]",
            "grep" => "[-Finv] [--] PATTERN [FILE...]",
            _ => "[-n N] [--] [FILE]",
        };
        return report(err, cmd, format_args!("usage: {cmd} {usage}"), 2);
    };
    let error_code = if cmd == "grep" { 2 } else { 1 };
    let output_id = file_id(
        streams
            .output
            .as_ref()
            .map_or_else(|| io::stdout().as_raw_handle(), |f| f.as_raw_handle()),
    );
    let mut selected = false;
    let mut failed = false;
    for i in 0..paths.len().max(1) {
        let name = paths.get(i).map_or("-", String::as_str);
        let label = (paths.len() > 1).then_some(name);
        let mut process = |handle: Option<RawHandle>, input: &mut dyn BufRead| {
            if output_id.is_some() && handle.and_then(file_id) == output_id {
                return Err(io::Error::other("input file is also the output"));
            }
            filter.process(input, out, label)
        };
        // A sourced script can share one open input file across several
        // commands. Do not lose head's read-ahead before the next command.
        let mut shared = |file: &File| {
            let mut reader = BufReader::new(file);
            let found = process(Some(file.as_raw_handle()), &mut reader)?;
            if matches!(filter, Filter::Head(_))
                && !reader.buffer().is_empty()
                && is_disk(file.as_raw_handle())
            {
                let unread = reader.buffer().len() as i64;
                reader.get_mut().seek(SeekFrom::Current(-unread))?;
            }
            Ok(found)
        };
        let result = if name == "-" {
            match &streams.input {
                Input::Inherit
                    if matches!(filter, Filter::Head(_)) && !io::stdin().is_terminal() =>
                {
                    io::stdin()
                        .as_handle()
                        .try_clone_to_owned()
                        .and_then(|h| shared(&File::from(h)))
                }
                Input::Inherit => {
                    process(Some(io::stdin().as_raw_handle()), &mut io::stdin().lock())
                }
                Input::Null => process(None, &mut io::empty()),
                Input::File(file) => shared(file),
            }
        } else {
            File::open(shell.path(name))
                .and_then(|f| process(Some(f.as_raw_handle()), &mut BufReader::new(f)))
        };
        match result {
            Ok(found) => selected |= found,
            // A short consumer such as head has already received its data.
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => break,
            Err(e) => {
                failed = true;
                report(err, cmd, format_args!("{name}: {e}"), error_code);
            }
        }
    }
    if failed {
        error_code
    } else {
        i32::from(cmd == "grep" && !selected)
    }
}
