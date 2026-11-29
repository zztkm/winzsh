use std::{ffi::c_void, io, mem::MaybeUninit};

use crate::{complete::Completion, state::Shell};

type Handle = *mut c_void;
type Bool = i32;
const STD_INPUT_HANDLE: u32 = (-10_i32) as u32;
const STD_OUTPUT_HANDLE: u32 = (-11_i32) as u32;
const PROCESSED_INPUT: u32 = 0x0001;
const LINE_INPUT: u32 = 0x0002;
const ECHO_INPUT: u32 = 0x0004;
const WINDOW_INPUT: u32 = 0x0008;
const KEY_EVENT: u16 = 1;
const WINDOW_BUFFER_SIZE_EVENT: u16 = 4;
const ALT_PRESSED: u32 = 0x0003;
const CTRL_PRESSED: u32 = 0x000c;

#[repr(C)]
#[derive(Clone, Copy)]
struct Coord {
    x: i16,
    y: i16,
}

#[repr(C)]
struct Rect {
    left: i16,
    top: i16,
    right: i16,
    bottom: i16,
}

#[repr(C)]
struct ScreenInfo {
    size: Coord,
    cursor: Coord,
    attributes: u16,
    window: Rect,
    maximum_window_size: Coord,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Key {
    down: Bool,
    repeats: u16,
    virtual_key: u16,
    scan: u16,
    unit: u16,
    control: u32,
}

#[repr(C)]
union Event {
    key: Key,
    _storage: [u32; 4],
}

#[repr(C)]
struct InputRecord {
    kind: u16,
    event: Event,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetStdHandle(kind: u32) -> Handle;
    fn GetConsoleMode(handle: Handle, mode: *mut u32) -> Bool;
    fn SetConsoleMode(handle: Handle, mode: u32) -> Bool;
    fn SetConsoleCtrlHandler(handler: Option<extern "system" fn(u32) -> Bool>, add: Bool) -> Bool;
    fn ReadConsoleInputW(
        handle: Handle,
        record: *mut InputRecord,
        count: u32,
        read: *mut u32,
    ) -> Bool;
    fn GetConsoleScreenBufferInfo(handle: Handle, info: *mut ScreenInfo) -> Bool;
    fn SetConsoleCursorPosition(handle: Handle, position: Coord) -> Bool;
    fn FillConsoleOutputCharacterW(
        handle: Handle,
        unit: u16,
        count: u32,
        origin: Coord,
        written: *mut u32,
    ) -> Bool;
    fn WriteConsoleW(
        handle: Handle,
        text: *const u16,
        count: u32,
        written: *mut u32,
        reserved: *mut c_void,
    ) -> Bool;
}

pub fn is_attached() -> bool {
    let mut mode = 0;
    // Require actual Win32 console handles; a named pipe is not sufficient
    // even when it is exposed by a terminal emulator.
    unsafe {
        GetConsoleMode(GetStdHandle(STD_INPUT_HANDLE), &mut mode) != 0
            && GetConsoleMode(GetStdHandle(STD_OUTPUT_HANDLE), &mut mode) != 0
    }
}

extern "system" fn ignore_interrupt(event: u32) -> Bool {
    // Control events are delivered to each attached process independently.
    i32::from(matches!(event, 0 | 1)) // CTRL_C_EVENT | CTRL_BREAK_EVENT
}

fn ok(success: Bool) -> io::Result<()> {
    if success == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

struct ModeGuard {
    handle: Handle,
    old: u32,
}

impl ModeGuard {
    fn change(handle: Handle, change: impl FnOnce(u32) -> u32) -> io::Result<Self> {
        let mut old = 0;
        // The standard input handle is borrowed and remains open for the guard's lifetime.
        unsafe {
            ok(GetConsoleMode(handle, &mut old))?;
            ok(SetConsoleMode(handle, change(old)))?;
        }
        Ok(Self { handle, old })
    }
}

impl Drop for ModeGuard {
    fn drop(&mut self) {
        unsafe {
            SetConsoleMode(self.handle, self.old);
        }
    }
}

struct Screen(Handle);

impl Screen {
    fn info(&self) -> io::Result<ScreenInfo> {
        let mut info = MaybeUninit::uninit();
        // A successful call initializes the entire Win32 structure.
        unsafe {
            ok(GetConsoleScreenBufferInfo(self.0, info.as_mut_ptr()))?;
            Ok(info.assume_init())
        }
    }

    fn write(&self, text: &str) -> io::Result<()> {
        // Limit each WriteConsoleW call and avoid splitting a surrogate pair.
        let mut buf = Vec::with_capacity(1024);
        for ch in text.chars() {
            buf.extend_from_slice(ch.encode_utf16(&mut [0; 2]));
            if buf.len() >= 1024 {
                self.write_units(&buf)?;
                buf.clear();
            }
        }
        self.write_units(&buf)
    }

    fn write_units(&self, text: &[u16]) -> io::Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        let mut written = 0;
        unsafe {
            ok(WriteConsoleW(
                self.0,
                text.as_ptr(),
                text.len() as u32,
                &mut written,
                std::ptr::null_mut(),
            ))?;
        }
        if written as usize != text.len() {
            return Err(io::ErrorKind::WriteZero.into());
        }
        Ok(())
    }

    fn position(&self, pos: Coord) -> io::Result<()> {
        unsafe { ok(SetConsoleCursorPosition(self.0, pos)) }
    }

    fn clear_row(&self) -> io::Result<usize> {
        let info = self.info()?;
        let count = u32::from(info.window.right.abs_diff(info.window.left)) + 1;
        let origin = Coord {
            x: info.window.left,
            y: info.cursor.y,
        };
        let mut written = 0;
        unsafe {
            ok(FillConsoleOutputCharacterW(
                self.0,
                b' ' as u16,
                count,
                origin,
                &mut written,
            ))?;
        }
        self.position(origin)?;
        // Leave the last column free so the editable view never wraps.
        Ok(count.saturating_sub(1) as usize)
    }
}

pub enum Read {
    Line(String),
    Interrupted,
    Eof,
}

pub struct Editor {
    input: Handle,
    screen: Screen,
    history: Vec<String>,
    _processed: ModeGuard,
}

impl Editor {
    pub fn new() -> io::Result<Self> {
        let (input, output) = unsafe {
            (
                GetStdHandle(STD_INPUT_HANDLE),
                GetStdHandle(STD_OUTPUT_HANDLE),
            )
        };
        let screen = Screen(output);
        screen.info()?;
        let processed = ModeGuard::change(input, |mode| mode | PROCESSED_INPUT)?;
        unsafe {
            ok(SetConsoleCtrlHandler(Some(ignore_interrupt), 1))?;
            // Clear any inherited ignore-Ctrl+C flag; unlike the handler above,
            // that flag would propagate to (and disable Ctrl+C in) children.
            if let Err(e) = ok(SetConsoleCtrlHandler(None, 0)) {
                SetConsoleCtrlHandler(Some(ignore_interrupt), 0);
                return Err(e);
            }
        }
        Ok(Self {
            input,
            screen,
            history: Vec::new(),
            _processed: processed,
        })
    }

    fn event(&self) -> io::Result<InputRecord> {
        loop {
            let mut record = MaybeUninit::uninit();
            let mut read = 0;
            // Read exactly one record, leaving typeahead for an external console program.
            unsafe {
                ok(ReadConsoleInputW(
                    self.input,
                    record.as_mut_ptr(),
                    1,
                    &mut read,
                ))?;
                if read == 1 {
                    return Ok(record.assume_init());
                }
            }
        }
    }

    fn redraw(&self, prompt: &str, line: &str, cursor: usize) -> io::Result<()> {
        let width = self.screen.clear_row()?;
        let (prompt, used) = fit_prompt(prompt, width);
        let room = width - used;
        let mut start = 0;
        let mut before: usize = line[..cursor].chars().map(columns).sum();
        while before > room.saturating_sub(1) && start < cursor {
            let ch = line[start..cursor].chars().next().unwrap();
            before -= columns(ch);
            start += ch.len_utf8();
        }
        self.screen.write(prompt)?;
        if start != 0 && room > 0 {
            self.screen.write("<")?;
        }
        self.screen.write(&line[start..cursor])?;
        let position = self.screen.info()?.cursor;
        let remaining = room.saturating_sub(before + usize::from(start != 0));
        let (tail, _) = fit(&line[cursor..], remaining);
        self.screen.write(tail)?;
        self.screen.position(position)
    }

    fn finish(&self, prompt: &str, line: &str, suffix: &str) -> io::Result<()> {
        self.screen.clear_row()?;
        self.screen.write(prompt)?;
        self.screen.write(line)?;
        self.screen.write(suffix)?;
        self.screen.write("\r\n")
    }

    pub fn read(&mut self, prompt: &str, shell: &Shell) -> io::Result<Read> {
        let _editing = ModeGuard::change(self.input, |mode| {
            (mode | WINDOW_INPUT) & !(PROCESSED_INPUT | LINE_INPUT | ECHO_INPUT)
        })?;
        let prompt: String = prompt
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        let info = self.screen.info()?;
        if info.cursor.x > info.window.left {
            self.screen.write("\r\n")?;
        }
        let mut line = String::new();
        let mut cursor = 0;
        let mut history_pos = self.history.len();
        let mut draft = String::new();
        let mut completion: Option<Completion> = None;
        let mut high_surrogate = None;
        self.redraw(&prompt, &line, cursor)?;
        loop {
            let event = self.event()?;
            if event.kind == WINDOW_BUFFER_SIZE_EVENT {
                self.redraw(&prompt, &line, cursor)?;
                continue;
            }
            if event.kind != KEY_EVENT {
                continue;
            }
            // Only KEY_EVENT records have an initialized Key member.
            let key = unsafe { event.event.key };
            // ConPTY (like Alt+Numpad input) can deliver UTF-16 units on
            // Alt release, with non-text key events between surrogate halves.
            if key.down == 0 && !(key.virtual_key == 0x12 && key.unit != 0) {
                continue;
            }
            let ctrl = key.control & CTRL_PRESSED != 0 && key.control & ALT_PRESSED == 0;
            if key.unit == 0 && matches!(key.virtual_key, 0x10..=0x12 | 0x60..=0x69) {
                continue;
            }
            let high = high_surrogate.take();
            if key.virtual_key != 0x09 {
                completion = None;
            }
            match key.virtual_key {
                _ if (key.virtual_key == 0x43 && ctrl) || key.unit == 3 => {
                    self.finish(&prompt, &line, "^C")?;
                    return Ok(Read::Interrupted);
                }
                0x44 | 0x5a if ctrl && line.is_empty() => {
                    self.finish(&prompt, "", "")?;
                    return Ok(Read::Eof);
                }
                0x0d => {
                    // Enter
                    self.finish(&prompt, &line, "")?;
                    if !line.trim().is_empty() && self.history.last() != Some(&line) {
                        self.history.push(line.clone());
                    }
                    return Ok(Read::Line(line));
                }
                0x09 => {
                    // Tab
                    let candidate = completion
                        .take()
                        .or_else(|| Completion::new(&line, cursor, shell));
                    if let Some(mut candidate) = candidate {
                        if candidate.advance(&mut line, &mut cursor) {
                            completion = Some(candidate);
                        }
                    }
                }
                0x26 if history_pos > 0 => {
                    // Up
                    if history_pos == self.history.len() {
                        draft.clone_from(&line);
                    }
                    history_pos = history_pos.saturating_sub(usize::from(key.repeats));
                    line.clone_from(&self.history[history_pos]);
                    cursor = line.len();
                }
                0x28 if history_pos < self.history.len() => {
                    // Down
                    history_pos = (history_pos + usize::from(key.repeats)).min(self.history.len());
                    line.clone_from(self.history.get(history_pos).unwrap_or(&draft));
                    cursor = line.len();
                }
                0x24 => cursor = 0,          // Home
                0x23 => cursor = line.len(), // End
                0x41 if ctrl => cursor = 0,
                0x45 if ctrl => cursor = line.len(),
                0x1b => {
                    line.clear();
                    cursor = 0;
                    history_pos = self.history.len();
                } // Escape
                _ => {
                    if (0xd800..=0xdbff).contains(&key.unit) {
                        high_surrogate = Some(key.unit);
                        continue;
                    }
                    let ch = if (0xdc00..=0xdfff).contains(&key.unit) {
                        high.and_then(|high| char::decode_utf16([high, key.unit]).next()?.ok())
                    } else {
                        char::from_u32(u32::from(key.unit))
                    };
                    for _ in 0..key.repeats {
                        match key.virtual_key {
                            0x25 => cursor = previous(&line, cursor),  // Left
                            0x27 => cursor += next_len(&line, cursor), // Right
                            0x08 => {
                                let start = previous(&line, cursor);
                                line.drain(start..cursor);
                                cursor = start;
                            }
                            0x2e => {
                                line.drain(cursor..cursor + next_len(&line, cursor));
                            }
                            _ => {
                                if let Some(ch) = ch.filter(|ch| !ch.is_control()) {
                                    line.insert(cursor, ch);
                                    cursor += ch.len_utf8();
                                }
                            }
                        }
                    }
                }
            }
            self.redraw(&prompt, &line, cursor)?;
        }
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        unsafe {
            SetConsoleCtrlHandler(Some(ignore_interrupt), 0);
        }
    }
}

fn next_len(line: &str, pos: usize) -> usize {
    line[pos..].chars().next().map_or(0, char::len_utf8)
}

fn previous(line: &str, pos: usize) -> usize {
    line[..pos].char_indices().next_back().map_or(0, |(i, _)| i)
}

fn columns(ch: char) -> usize {
    // A conservative bound for the viewport. Query the real cursor position
    // after writing the prefix instead of guessing the terminal's Unicode widths.
    if ch.is_ascii() { 1 } else { 2 }
}

fn fit_prompt(prompt: &str, width: usize) -> (&str, usize) {
    // Keep the full prompt when possible. Leave room for the scroll marker
    // and one wide input character, rather than reserving half the row.
    fit(prompt, width.saturating_sub(3))
}

fn fit(text: &str, width: usize) -> (&str, usize) {
    let mut used = 0;
    for (i, ch) in text.char_indices() {
        if used + columns(ch) > width {
            return (&text[..i], used);
        }
        used += columns(ch);
    }
    (text, used)
}

#[cfg(test)]
mod tests {
    use super::fit_prompt;

    #[test]
    fn prompt_can_use_more_than_half_the_row() {
        let prompt = r"C:\Users\takum\dev\github.com\zztkm\winzsh> ";
        // An 80-column console has 79 usable columns before wrapping.
        assert!(prompt.len() > 79 / 2);
        assert_eq!(fit_prompt(prompt, 79), (prompt, prompt.len()));
    }

    #[test]
    fn prompt_leaves_room_for_editing_in_a_narrow_console() {
        assert_eq!(fit_prompt("作業> ", 7), ("作業", 4));
        assert_eq!(fit_prompt("作業> ", 2), ("", 0));
    }
}
