use super::{Coord, Handle, PROCESSED_OUTPUT, Screen, SetConsoleMode, WRAP_AT_EOL_OUTPUT, ok};
use std::{
    collections::HashMap,
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr,
};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateConsoleScreenBuffer(
        access: u32,
        share: u32,
        security: Handle,
        flags: u32,
        data: Handle,
    ) -> Handle;
    fn SetConsoleScreenBufferSize(handle: Handle, size: Coord) -> i32;
}

// The host, font and console text measurement mode determine cell widths. In
// particular legacy conhost and Windows Terminal can disagree about a single
// emoji sequence. Probe once per distinct non-ASCII grapheme, off screen.
#[derive(Default)]
pub(super) struct Widths {
    buffer: Option<OwnedHandle>,
    cache: HashMap<String, usize>,
}

impl Widths {
    pub fn measure(&mut self, text: &str) -> io::Result<usize> {
        if let Some(&width) = self.cache.get(text) {
            return Ok(width);
        }
        if self.buffer.is_none() {
            // GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE,
            // CONSOLE_TEXTMODE_BUFFER. Never activate this buffer.
            let raw = unsafe {
                CreateConsoleScreenBuffer(0xc0000000, 3, ptr::null_mut(), 1, ptr::null_mut())
            };
            if raw as isize == -1 {
                return Err(io::Error::last_os_error());
            }
            let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
            let size = Screen(raw).info()?.size;
            unsafe {
                ok(SetConsoleMode(raw, PROCESSED_OUTPUT | WRAP_AT_EOL_OUTPUT))?;
                // Even in a one-cell viewport, a wide glyph must be measurable
                // without clipping or scrolling the probe buffer.
                if size.x < 16 || size.y < 2 {
                    ok(SetConsoleScreenBufferSize(
                        raw,
                        Coord {
                            x: size.x.max(16),
                            y: size.y.max(2),
                        },
                    ))?;
                }
            }
            self.buffer = Some(handle);
        }
        let screen = Screen(self.buffer.as_ref().unwrap().as_raw_handle());
        screen.position(Coord { x: 0, y: 0 })?;
        screen.write(text)?;
        let info = screen.info()?;
        let width = info.cursor.y as usize * info.size.x as usize + info.cursor.x as usize;
        self.cache.insert(text.into(), width);
        Ok(width)
    }
}
