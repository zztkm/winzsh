use std::{
    fs::File,
    io::{self, Read},
    os::windows::io::OwnedHandle,
    thread,
};

use super::{Streams, report};
use crate::{state::Shell, syntax::Program};

const EVALUATION_LIMIT: usize = 32;
const CAPTURE_LIMIT: u64 = 16 * 1024 * 1024;

impl Shell {
    pub fn call_function(&mut self, name: &str, streams: &Streams) -> i32 {
        let Some(body) = self.functions.get(name).cloned() else {
            return report(&mut streams.stderr(), name, "function not defined", 127);
        };
        if self.evaluation_depth >= EVALUATION_LIMIT {
            return report(
                &mut streams.stderr(),
                name,
                "evaluation nesting limit exceeded",
                1,
            );
        }
        self.evaluation_depth += 1;
        let status = self
            .run_program(&body, &streams.for_compound())
            .unwrap_or(0);
        self.evaluation_depth -= 1;
        status
    }

    pub(super) fn substitute(&self, program: &Program, streams: &Streams) -> Result<String, i32> {
        let error = |e: io::Error| report(&mut streams.stderr(), "$(...)", e, 1);
        if self.evaluation_depth >= EVALUATION_LIMIT {
            return Err(error(io::Error::other("evaluation nesting limit exceeded")));
        }
        let (read, write) = io::pipe().map_err(error)?;
        // Drain concurrently: even a builtin can fill the pipe before returning.
        let capture = thread::Builder::new()
            .spawn(move || {
                let mut bytes = Vec::new();
                read.take(CAPTURE_LIMIT + 1).read_to_end(&mut bytes)?;
                if bytes.len() as u64 > CAPTURE_LIMIT {
                    return Err(io::Error::other("output exceeds 16 MiB"));
                }
                Ok(bytes)
            })
            .map_err(error)?;
        let mut inner = streams.for_compound();
        inner.output = Some(File::from(OwnedHandle::from(write)).into());
        let mut shell = self.clone();
        shell.evaluation_depth += 1;
        let status = shell.run_program(program, &inner).unwrap_or(0);
        drop(inner);
        let bytes = capture
            .join()
            .map_err(|_| error(io::Error::other("capture worker failed")))?
            .map_err(error)?;
        if status != 0 {
            return Err(status);
        }
        let mut output = String::from_utf8(bytes).map_err(|e| error(io::Error::other(e)))?;
        let mut text = output.as_str();
        while let Some(line) = text
            .strip_suffix("\r\n")
            .or_else(|| text.strip_suffix('\n'))
        {
            text = line;
        }
        output.truncate(text.len());
        Ok(output)
    }
}
