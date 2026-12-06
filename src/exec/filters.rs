use std::{
    collections::VecDeque,
    fs::File,
    io::{self, BufRead, BufReader, IsTerminal, Seek, SeekFrom, Write},
    os::windows::io::{AsHandle, AsRawHandle, RawHandle},
};

use super::{Input, Shell, Streams, flags, report};

enum Filter {
    Cat,
    Head(usize),
    Tail(usize),
}

impl Filter {
    fn parse<'a>(cmd: &str, args: &'a [String]) -> Option<(Self, &'a [String])> {
        match cmd {
            "cat" => Some((Self::Cat, flags(args, "")?.1)),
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

    fn process(&self, input: &mut dyn BufRead, out: &mut dyn Write) -> io::Result<()> {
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
        }
        Ok(())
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

const FILE_TYPE_DISK: u32 = 1;
const FILE_TYPE_PIPE: u32 = 3;

fn file_type(handle: RawHandle) -> u32 {
    // SAFETY: the caller borrows the handle from a live stream.
    unsafe { GetFileType(handle) }
}

fn file_id(handle: RawHandle) -> Option<(u32, [u32; 2])> {
    if file_type(handle) != FILE_TYPE_DISK {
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
            _ => "[-n N] [--] [FILE]",
        };
        return report(err, cmd, format_args!("usage: {cmd} {usage}"), 2);
    };
    let output_id = file_id(
        streams
            .output
            .as_ref()
            .map_or_else(|| io::stdout().as_raw_handle(), |f| f.as_raw_handle()),
    );
    let mut status = 0;
    for i in 0..paths.len().max(1) {
        let name = paths.get(i).map_or("-", String::as_str);
        let mut process = |handle: Option<RawHandle>, input: &mut dyn BufRead| {
            if output_id.is_some() && handle.and_then(file_id) == output_id {
                return Err(io::Error::other("input file is also the output"));
            }
            filter.process(input, out)
        };
        let mut from_handle = |file: &File| {
            let handle = file.as_raw_handle();
            if !matches!(filter, Filter::Head(_)) || streams.input.is_single_use() {
                return process(Some(handle), &mut BufReader::new(file));
            }

            // A later command may inherit the same OS handle, not our buffer.
            // Pipes cannot rewind, so read only through the requested newline.
            // Single-use pipeline inputs still take the buffered path above.
            let kind = file_type(handle);
            if kind == FILE_TYPE_PIPE {
                return process(Some(handle), &mut BufReader::with_capacity(1, file));
            }

            let mut reader = BufReader::new(file);
            process(Some(handle), &mut reader)?;
            if kind == FILE_TYPE_DISK && !reader.buffer().is_empty() {
                let unread = reader.buffer().len() as i64;
                reader.get_mut().seek(SeekFrom::Current(-unread))?;
            }
            Ok(())
        };
        let result = if name == "-" {
            match &streams.input {
                Input::Inherit | Input::InheritOnce
                    if matches!(filter, Filter::Head(_)) && !io::stdin().is_terminal() =>
                {
                    io::stdin()
                        .as_handle()
                        .try_clone_to_owned()
                        .and_then(|h| from_handle(&File::from(h)))
                }
                Input::Inherit | Input::InheritOnce => {
                    process(Some(io::stdin().as_raw_handle()), &mut io::stdin().lock())
                }
                Input::Null => process(None, &mut io::empty()),
                Input::File { file, .. } => from_handle(file),
            }
        } else {
            File::open(shell.path(name))
                .and_then(|f| process(Some(f.as_raw_handle()), &mut BufReader::new(f)))
        };
        if let Err(e) = result {
            // A short consumer such as head has already received its data.
            if e.kind() == io::ErrorKind::BrokenPipe {
                break;
            }
            status = report(err, cmd, format_args!("{name}: {e}"), 1);
        }
    }
    status
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::io::Read;

    // Fail instead of hanging if the filter repeats a line read after EOF.
    // A reader may return an error on a subsequent read; the filters must
    // already have stopped on the first empty read.
    struct FiniteReader<R>(R, bool);

    impl<R: BufRead> Read for FiniteReader<R> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.0.read(buf)
        }
    }

    impl<R: BufRead> BufRead for FiniteReader<R> {
        fn fill_buf(&mut self) -> io::Result<&[u8]> {
            self.0.fill_buf()
        }

        fn consume(&mut self, amount: usize) {
            self.0.consume(amount);
        }

        fn read_until(&mut self, byte: u8, buf: &mut Vec<u8>) -> io::Result<usize> {
            if self.1 {
                return Err(io::Error::other("unexpected second line read after EOF"));
            }
            let len = self.0.read_until(byte, buf)?;
            self.1 = len == 0;
            Ok(len)
        }
    }

    #[test]
    fn tail_stops_at_the_first_eof() {
        let mut reader = FiniteReader(io::empty(), false);
        let mut output = Vec::new();
        Filter::Tail(1).process(&mut reader, &mut output).unwrap();
        assert!(output.is_empty());
    }

    proptest! {
        #[test]
        fn filters_match_a_binary_line_slice_model(
            input in proptest::collection::vec(
                prop_oneof![Just(b'\n'), Just(b'\r'), Just(0), any::<u8>()],
                0..256,
            ),
            count in prop_oneof![0usize..64, Just(usize::MAX)],
        ) {
            let lines: Vec<&[u8]> = input.split_inclusive(|&byte| byte == b'\n').collect();
            let head_end: usize = lines.iter().take(count).map(|line| line.len()).sum();
            let tail_start: usize = lines.iter().take(lines.len().saturating_sub(count))
                .map(|line| line.len()).sum();
            for (filter, expected) in [
                (Filter::Cat, &input[..]),
                (Filter::Head(count), &input[..head_end]),
                (Filter::Tail(count), &input[tail_start..]),
            ] {
                // Small buffers force read_until to assemble lines across reads.
                let mut reader = FiniteReader(BufReader::with_capacity(3, input.as_slice()), false);
                let mut out = Vec::new();
                filter.process(&mut reader, &mut out).unwrap();
                prop_assert_eq!(out, expected);
                if matches!(filter, Filter::Head(_)) {
                    let mut unread = Vec::new();
                    reader.read_to_end(&mut unread).unwrap();
                    prop_assert_eq!(unread, &input[head_end..]);
                }
            }
        }
    }

    #[test]
    fn filter_propagates_an_output_error() {
        struct ClosedOutput;
        impl Write for ClosedOutput {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        for filter in [Filter::Cat, Filter::Head(1), Filter::Tail(1)] {
            assert_eq!(
                filter
                    .process(&mut &b"one\r\ntwo"[..], &mut ClosedOutput)
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::BrokenPipe
            );
        }
    }
}
