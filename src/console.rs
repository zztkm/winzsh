use std::{ffi::c_void, io, mem::MaybeUninit};

use crate::{
    complete::{Completion, NextTab},
    state::Shell,
    syntax::input::starts_function,
};

mod history_search;
mod layout;
mod prompt_process;
mod view;
mod width;
use history_search::HistorySearch;
use view::InputView;

type Handle = *mut c_void;
type Bool = i32;
const STD_INPUT_HANDLE: u32 = (-10_i32) as u32;
const STD_OUTPUT_HANDLE: u32 = (-11_i32) as u32;
const PROCESSED_INPUT: u32 = 0x0001;
const LINE_INPUT: u32 = 0x0002;
const ECHO_INPUT: u32 = 0x0004;
const WINDOW_INPUT: u32 = 0x0008;
const PROCESSED_OUTPUT: u32 = 0x0001;
const WRAP_AT_EOL_OUTPUT: u32 = 0x0002;
const DISABLE_NEWLINE_AUTO_RETURN: u32 = 0x0008;
const VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;
const SGR_RESET: &str = "\x1b[0m";
const SGR_FOREGROUND_RESET: &str = "\x1b[39m";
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
    fn FillConsoleOutputAttribute(
        handle: Handle,
        attribute: u16,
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

// Never send screen controls to an inherited pipe or file.
pub fn clear() -> io::Result<()> {
    let handle = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
    let mut mode = 0;
    if unsafe { GetConsoleMode(handle, &mut mode) } == 0 {
        return Ok(());
    }
    let screen = Screen(handle);
    let info = screen.info()?;
    for y in info.window.top..=info.window.bottom {
        screen.erase_row(&info, y)?;
    }
    screen.position(Coord {
        x: info.window.left,
        y: info.window.top,
    })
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

    fn write_prompt(&self, prompt: &Prompt, start: usize, visible: &str) -> io::Result<()> {
        let Some(styled) = prompt.styled(start, visible) else {
            return self.write(visible);
        };
        let Ok(_vt) = ModeGuard::change(self.0, |mode| {
            mode | PROCESSED_OUTPUT | VIRTUAL_TERMINAL_PROCESSING
        }) else {
            return self.write(visible);
        };
        let written = self.write(&styled);
        // Reset before drawing editable text, even after a partial write.
        let reset = self.write(prompt.reset);
        written.and(reset)
    }

    fn position(&self, pos: Coord) -> io::Result<()> {
        unsafe { ok(SetConsoleCursorPosition(self.0, pos)) }
    }

    fn paint_row(
        &self,
        info: &ScreenInfo,
        y: i16,
        prompt: Option<(&Prompt, usize, &str)>,
        text: &str,
    ) -> io::Result<()> {
        let write = || {
            self.position(Coord {
                x: info.window.left,
                y,
            })?;
            if let Some((prompt, start, visible)) = prompt {
                self.write_prompt(prompt, start, visible)?;
            }
            self.write(text)
        };
        // ConPTY can present a clear and a write as separate frames. Keep the
        // old row visible until it is overwritten, then clear only its tail.
        write()?;
        let prefix = prompt.map_or("", |(_, _, visible)| visible);
        if prefix.is_ascii() && text.is_ascii() {
            // ASCII has a known width, even if the cursor sticks to the last column.
            let cells = prefix.len() + text.len();
            if cells <= usize::from(info.window.right.abs_diff(info.window.left)) {
                self.erase_row_tail(info, y, info.window.left + cells as i16)?;
            }
            return Ok(());
        }

        // Grapheme widths used for wrapping aren't necessarily additive when
        // the console joins prompt and input or splits text at an SGR change.
        let end = self.info()?.cursor;
        if end.y == y && end.x >= info.window.left {
            self.erase_row_tail(info, y, end.x)?;
            if end.x == info.window.right && end.x == info.size.x - 1 {
                // With wrapping disabled, the cursor may either be at the
                // first unused cell or stuck on a cell just written. Clear
                // that one cell and replay the row so both cases are correct.
                write()?;
            }
        }
        Ok(())
    }

    fn erase_row(&self, info: &ScreenInfo, y: i16) -> io::Result<()> {
        self.erase_row_tail(info, y, info.window.left)
    }

    fn erase_row_tail(&self, info: &ScreenInfo, y: i16, start: i16) -> io::Result<()> {
        if start > info.window.right {
            return Ok(());
        }
        let count = u32::from(info.window.right.abs_diff(start)) + 1;
        let origin = Coord { x: start, y };
        let mut written = 0;
        unsafe {
            ok(FillConsoleOutputCharacterW(
                self.0,
                b' ' as u16,
                count,
                origin,
                &mut written,
            ))?;
            // Clearing characters alone leaves the previous prompt's background.
            ok(FillConsoleOutputAttribute(
                self.0,
                info.attributes,
                count,
                origin,
                &mut written,
            ))?;
        }
        Ok(())
    }
}

pub enum Read {
    Line(String),
    Function(String),
    Interrupted,
    Eof,
}

fn ctrl_letter(letter: u8) -> Option<u16> {
    match letter {
        // Builtin editing keys and terminal encodings of Enter, Tab and Backspace.
        b'A' | b'C' | b'D' | b'E' | b'H' | b'I' | b'J' | b'M' | b'R' | b'Z' => None,
        b'A'..=b'Z' => Some(u16::from(letter - b'A' + 1)),
        _ => None,
    }
}

pub fn binding_key(key: &str) -> Option<u16> {
    let (modifier, key) = key.split_once('+')?;
    if !modifier.eq_ignore_ascii_case("ctrl") {
        return None;
    }
    match key.as_bytes() {
        [b']'] => Some(0x1d),
        [letter] => ctrl_letter(letter.to_ascii_uppercase()),
        _ => None,
    }
}

fn binding_event(key: Key, ctrl: bool) -> Option<u16> {
    if key.control & ALT_PRESSED != 0 {
        return None;
    }
    // A ConPTY can deliver only the control unit; native Win32 can also
    // deliver the virtual key with no Unicode unit.
    match key.unit {
        0x1d => Some(0x1d),
        1..=26 => ctrl_letter(key.unit as u8 - 1 + b'A'),
        0 if ctrl && key.virtual_key == 0xdd => Some(0x1d), // VK_OEM_6
        0 if ctrl => u8::try_from(key.virtual_key).ok().and_then(ctrl_letter),
        _ => None,
    }
}

pub struct Editor {
    input: Handle,
    screen: Screen,
    history: Vec<String>,
    resume: Option<(String, usize)>,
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
            resume: None,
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

    pub fn read(&mut self, shell: &Shell, continuing: bool) -> io::Result<Read> {
        let prompt = if continuing {
            Prompt::parse("> ", false)
        } else {
            Prompt::for_shell(shell)
        };
        let _editing = ModeGuard::change(self.input, |mode| {
            (mode | WINDOW_INPUT) & !(PROCESSED_INPUT | LINE_INPUT | ECHO_INPUT)
        })?;
        let info = self.screen.info()?;
        if info.cursor.x > info.window.left {
            self.screen.write("\r\n")?;
        }
        let (mut line, mut cursor) = self.resume.take().unwrap_or_default();
        let mut history_pos = self.history.len();
        let mut draft = String::new();
        let mut next_tab = NextTab::Complete;
        let mut search: Option<HistorySearch<'_>> = None;
        let mut high_surrogate = None;
        let mut view = InputView::new(&prompt, &self.screen)?;
        let mut glyphs = view.glyphs(&line)?;
        view.redraw(&line, &glyphs, cursor, &[])?;
        loop {
            let event = self.event()?;
            if event.kind == WINDOW_BUFFER_SIZE_EVENT {
                glyphs = view.resize(&line)?;
                if let Some(active) = &search {
                    view.redraw_search(active.query(), active.selected())?;
                } else {
                    view.redraw(&line, &glyphs, cursor, next_tab.listed())?;
                }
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
            if (0xd800..=0xdbff).contains(&key.unit) {
                high_surrogate = Some(key.unit);
                continue;
            }
            let ch = if (0xdc00..=0xdfff).contains(&key.unit) {
                high.and_then(|high| char::decode_utf16([high, key.unit]).next()?.ok())
            } else {
                char::from_u32(u32::from(key.unit))
            }
            .filter(|ch| !ch.is_control());
            if key.virtual_key != 0x09 {
                next_tab = NextTab::Complete;
            }
            match key.virtual_key {
                _ if (key.virtual_key == 0x43 && ctrl) || key.unit == 3 => {
                    view.finish(if search.is_some() { "" } else { &line }, "^C")?;
                    return Ok(Read::Interrupted);
                }
                0x52 if ctrl => {
                    if let Some(active) = &mut search {
                        active.older(key.repeats);
                    } else {
                        let mut active = HistorySearch::new(&self.history);
                        active.older(key.repeats.saturating_sub(1));
                        search = Some(active);
                    }
                }
                _ if let Some(active) = &mut search => match key.virtual_key {
                    0x1b => search = None, // Escape restores the unmodified line and cursor.
                    0x09 | 0x0d => {
                        if let Some(candidate) = active.selected() {
                            line.clear();
                            line.push_str(candidate);
                            cursor = line.len();
                            history_pos = self.history.len();
                            search = None;
                            if key.virtual_key == 0x0d {
                                break;
                            }
                        }
                    }
                    0x08 => active.backspace(key.repeats)?,
                    _ => {
                        if let Some(ch) = ch {
                            active.push(ch, key.repeats);
                        }
                    }
                },
                _ if !continuing
                    && let Some(name) =
                        binding_event(key, ctrl).and_then(|key| shell.bindings.get(&key)) =>
                {
                    view.clear()?;
                    self.resume = Some((line, cursor));
                    return Ok(Read::Function(name.clone()));
                }
                0x44 | 0x5a if ctrl && line.is_empty() => {
                    view.finish("", "")?;
                    return Ok(Read::Eof);
                }
                0x0d => break, // Enter
                0x09 if matches!(next_tab, NextTab::Listed(_)) => continue,
                0x09 => {
                    // Tab
                    for _ in 0..key.repeats {
                        match next_tab {
                            NextTab::Complete => {
                                let Some(completion) = Completion::new(&line, cursor, shell) else {
                                    break;
                                };
                                next_tab = completion.apply(&mut line, &mut cursor);
                            }
                            NextTab::Show(candidates) => {
                                next_tab = NextTab::Listed(candidates.into_names());
                                break;
                            }
                            NextTab::Listed(_) => break,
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
                    let repeats = key.repeats as isize;
                    match key.virtual_key {
                        0x25 => cursor = glyphs.shift(cursor, -repeats), // Left
                        0x27 => cursor = glyphs.shift(cursor, repeats),  // Right
                        0x08 => {
                            let start = glyphs.shift(cursor, -repeats);
                            line.drain(start..cursor);
                            cursor = start;
                        }
                        0x2e => {
                            line.drain(cursor..glyphs.shift(cursor, repeats));
                        }
                        _ => {
                            if let Some(ch) = ch {
                                for _ in 0..key.repeats {
                                    line.insert(cursor, ch);
                                    cursor += ch.len_utf8();
                                }
                            }
                        }
                    }
                }
            }
            if let Some(active) = &search {
                view.redraw_search(active.query(), active.selected())?;
            } else {
                glyphs = view.glyphs(&line)?;
                cursor = glyphs.shift(cursor, 0);
                view.redraw(&line, &glyphs, cursor, next_tab.listed())?;
            }
        }
        view.finish(&line, "")?;
        if !continuing
            && !starts_function(&line)
            && !line.trim().is_empty()
            && self.history.last() != Some(&line)
        {
            self.history.push(line.clone());
        }
        Ok(Read::Line(line))
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        unsafe {
            SetConsoleCtrlHandler(Some(ignore_interrupt), 0);
        }
    }
}

struct Prompt {
    text: String,
    // Store SGR parameters at byte offsets in the control-free text.
    styles: Vec<(usize, String)>,
    reset: &'static str,
}

impl Prompt {
    fn for_shell(shell: &Shell) -> Self {
        if let Some(prompt) = Self::external(shell) {
            prompt
        } else if let Some(text) = shell.env.get("PROMPT") {
            Self::parse(text, true)
        } else {
            Self::builtin(&shell.prompt_directory(), shell.get("NO_COLOR").is_empty())
        }
    }

    fn external(shell: &Shell) -> Option<Self> {
        let path = shell.resolve_prompt_exe(shell.get("PROMPT_COMMAND"))?;
        let bytes = prompt_process::capture(shell.external(&path, &[]).ok()?)?;
        Self::from_stdout(&bytes)
    }

    fn from_stdout(bytes: &[u8]) -> Option<Self> {
        let mut text = std::str::from_utf8(bytes).ok()?;
        while let Some(line) = text.strip_suffix('\n') {
            text = line.strip_suffix('\r').unwrap_or(line);
        }
        (!text.is_empty()).then(|| Self::parse(text, true))
    }

    fn builtin(directory: &str, color: bool) -> Self {
        // Soft Teal (#7FD6D2) and Amber (#F2B84B), foreground only.
        const DIRECTORY_SGR: &str = "38;2;127;214;210";
        const MARKER_SGR: &str = "38;2;242;184;75";

        let mut prompt = Self::parse(directory, false);
        let marker = prompt.text.len();
        prompt.text.push_str("> ");
        if color {
            prompt.styles.push((0, DIRECTORY_SGR.into()));
            prompt.styles.push((marker, MARKER_SGR.into()));
            prompt.reset = SGR_FOREGROUND_RESET;
        }
        prompt
    }

    fn parse(mut input: &str, allow_sgr: bool) -> Self {
        let mut prompt = Self {
            text: String::new(),
            styles: Vec::new(),
            reset: SGR_RESET,
        };
        while let Some(ch) = input.chars().next() {
            if allow_sgr && let Some((params, rest)) = sgr(input) {
                prompt.styles.push((prompt.text.len(), params.into()));
                input = rest;
                continue;
            }
            prompt.text.push(if ch.is_control() { ' ' } else { ch });
            input = &input[ch.len_utf8()..];
        }
        prompt
    }

    fn styled(&self, row_start: usize, visible: &str) -> Option<String> {
        // Each row is painted independently (earlier rows may be offscreen).
        // Replay prior SGR changes at column zero, including selective resets.
        let mut styles = self
            .styles
            .iter()
            .map(|(offset, params)| (offset.saturating_sub(row_start), params))
            .take_while(|(offset, _)| *offset < visible.len())
            .peekable();
        styles.peek()?;
        let mut out = String::new();
        let mut start = 0;
        for (offset, params) in styles {
            out.push_str(&visible[start..offset]);
            out.push_str("\x1b[");
            out.push_str(params);
            out.push('m');
            start = offset;
        }
        out.push_str(&visible[start..]);
        Some(out)
    }
}

fn sgr(input: &str) -> Option<(&str, &str)> {
    let tail = input
        .strip_prefix("\x1b[")
        .or_else(|| input.strip_prefix(r"\e["))?;
    let end = tail
        .bytes()
        .take_while(|b| b.is_ascii_digit() || *b == b';')
        .count();
    Some((&tail[..end], tail[end..].strip_prefix('m')?))
}

#[cfg(test)]
mod tests {
    use super::{Prompt, Shell};

    #[test]
    fn prompt_accepts_literal_esc_and_backslash_e_sgr() {
        let prompt = Prompt::parse("\x1b[38;2;1;2;3m色\\e[0m> ", true);
        assert_eq!(prompt.text, "色> ");
        assert_eq!(
            prompt.styled(0, &prompt.text).as_deref(),
            Some("\x1b[38;2;1;2;3m色\x1b[0m> ")
        );
    }

    #[test]
    fn wrapped_prompt_rows_restore_sgr_without_repeating_text() {
        let prompt = Prompt::parse(r"\e[1m作\e[32m業中\e[22m> ", true);
        assert_eq!(prompt.styled(0, "作").as_deref(), Some("\x1b[1m作"));
        assert_eq!(
            prompt.styled("作業".len(), "中>").as_deref(),
            Some("\x1b[1m\x1b[32m中\x1b[22m>")
        );
        assert_eq!(
            prompt.styled("作".len(), "?").as_deref(),
            Some("\x1b[1m\x1b[32m?")
        );
    }

    #[test]
    fn prompt_does_not_pass_other_controls_to_the_console() {
        let prompt = Prompt::parse("\x1b[2J\x1b]0;title\x07\n\\e[H\x1b[32", true);
        assert_eq!(prompt.text, " [2J ]0;title  \\e[H [32");
        assert_eq!(prompt.styled(0, &prompt.text), None);
    }

    #[test]
    fn default_prompt_colors_the_foreground_and_keeps_the_path_literal() {
        let directory = r"C:\作業\e[32m";
        let prompt = Prompt::builtin(directory, true);
        assert_eq!(prompt.text, format!("{directory}> "));
        assert_eq!(
            prompt.styled(0, &prompt.text),
            Some(format!(
                "\x1b[38;2;127;214;210m{directory}\x1b[38;2;242;184;75m> "
            ))
        );
        assert_eq!(
            prompt.styled(0, directory),
            Some(format!("\x1b[38;2;127;214;210m{directory}"))
        );
        assert_eq!(prompt.reset, "\x1b[39m");
    }

    #[test]
    fn external_prompt_preserves_utf8_sgr_and_trailing_spaces() {
        let prompt = Prompt::from_stdout("\x1b[32m(main) 🦀 \r\n\n".as_bytes()).unwrap();
        assert_eq!(prompt.text, "(main) 🦀 ");
        assert_eq!(
            prompt.styled(0, &prompt.text).as_deref(),
            Some("\x1b[32m(main) 🦀 ")
        );
        assert!(Prompt::from_stdout(b"\r\n").is_none());
        assert!(Prompt::from_stdout(&[0xff]).is_none());
    }

    fn prompt_fixture() -> (crate::test_support::Temp, Shell) {
        let dir = crate::test_support::Temp::new();
        std::fs::write(dir.0.join("prompt.exe"), crate::test_support::probe()).unwrap();
        let mut shell = Shell::new().unwrap();
        shell.cwd.clone_from(&dir.0);
        shell.status = 23;
        for (key, value) in [
            ("PATH", dir.0.to_str().unwrap()),
            ("PROMPT_COMMAND", "prompt.exe"),
            ("PROMPT", "fallback> "),
            ("LABEL", "日本語"),
        ] {
            shell.env.insert(key.into(), value.into());
        }
        (dir, shell)
    }

    #[test]
    fn external_prompt_accepts_complete_output_only_up_to_limit() {
        let (_dir, mut shell) = prompt_fixture();
        for (mode, expected) in [
            ("ok", "日本語> ".into()),
            ("16384", "x".repeat(16384)),
            ("16385", "fallback> ".into()),
            ("failed", "fallback> ".into()),
        ] {
            shell.env.insert("WINZSH_TEST_PROMPT".into(), mode.into());
            assert_eq!(Prompt::for_shell(&shell).text, expected, "{mode}");
            assert_eq!(shell.status, 23);
        }
    }

    #[test]
    fn stalled_prompt_and_descendant_holding_stdout_are_reaped() {
        use std::time::{Duration, Instant};
        for (mode, expected) in [
            ("stall", "fallback> "),
            ("descendant", "fallback> "),
            ("closed-output", "root output"),
        ] {
            let (dir, mut shell) = prompt_fixture();
            shell.env.insert("WINZSH_TEST_PROMPT".into(), mode.into());
            let start = Instant::now();
            assert_eq!(Prompt::for_shell(&shell).text, expected, "{mode}");
            assert_eq!(shell.status, 23);
            let held = dir.0.join("held");
            // The fixture would release this exclusive file after 6s by itself.
            loop {
                assert!(
                    start.elapsed() < Duration::from_secs(4),
                    "{mode} not cleaned up"
                );
                if std::fs::File::open(&held).is_ok() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }

    #[test]
    fn unavailable_external_prompt_falls_back_to_fixed_prompt() {
        let mut shell = Shell::new().unwrap();
        shell.env.insert("PROMPT".into(), "fallback> ".into());
        shell.env.insert("PATH".into(), String::new());
        for path in [
            "",
            "my_prompt",
            "zprompt.exe",
            "zprompt.exe --flag",
            r"C:\missing\winzsh-test-missing.exe",
            r"C:\test.cmd",
        ] {
            shell.env.insert("PROMPT_COMMAND".into(), path.into());
            assert_eq!(Prompt::for_shell(&shell).text, "fallback> ");
        }
    }

    #[test]
    fn no_color_disables_only_the_default_prompt_style() {
        let mut shell = Shell::new().unwrap();
        shell.env.remove("PROMPT_COMMAND");
        shell.env.remove("PROMPT");
        shell.env.insert("NO_COLOR".into(), "1".into());

        let prompt = Prompt::for_shell(&shell);
        assert_eq!(prompt.text, format!("{}> ", shell.prompt_directory()));
        assert_eq!(prompt.styled(0, &prompt.text), None);

        shell.env.insert("NO_COLOR".into(), String::new());
        let prompt = Prompt::for_shell(&shell);
        assert!(prompt.styled(0, &prompt.text).is_some());

        shell.env.insert("NO_COLOR".into(), "1".into());
        shell.env.insert("PROMPT".into(), r"\e[32mcustom> ".into());
        let prompt = Prompt::for_shell(&shell);
        assert_eq!(prompt.text, "custom> ");
        assert_eq!(
            prompt.styled(0, &prompt.text).as_deref(),
            Some("\x1b[32mcustom> ")
        );
        assert_eq!(prompt.reset, "\x1b[0m");

        shell.env.remove("NO_COLOR");
        shell.env.insert("PROMPT".into(), "plain> ".into());
        let prompt = Prompt::for_shell(&shell);
        assert_eq!(prompt.text, "plain> ");
        assert_eq!(prompt.styled(0, &prompt.text), None);
    }
}
