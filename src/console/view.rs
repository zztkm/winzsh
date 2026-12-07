use super::{
    Coord, DISABLE_NEWLINE_AUTO_RETURN, ModeGuard, PROCESSED_OUTPUT, Prompt, Screen, ScreenInfo,
    WRAP_AT_EOL_OUTPUT,
    layout::{Glyphs, Layout},
    width::Widths,
};
use std::io;

// Physical footprint of this read only. Locate it relative to the console's
// live cursor, not an absolute Y saved before the window scrolled.
pub(super) struct InputView<'a> {
    prompt: &'a Prompt,
    screen: &'a Screen,
    prompt_glyphs: Glyphs,
    widths: Widths,
    first: usize,
    painted: Vec<String>,
    buffer_width: i16,
    caret_row: usize,
    caret_byte: usize,
}

impl<'a> InputView<'a> {
    pub fn new(prompt: &'a Prompt, screen: &'a Screen) -> io::Result<Self> {
        let mut widths = Widths::default();
        Ok(Self {
            prompt,
            screen,
            prompt_glyphs: Glyphs::new(&prompt.text, |g| widths.measure(screen, g))?,
            widths,
            first: 0,
            painted: Vec::new(),
            buffer_width: 0,
            caret_row: 0,
            caret_byte: 0,
        })
    }

    pub fn glyphs(&mut self, text: &str) -> io::Result<Glyphs> {
        Glyphs::new(text, |g| self.widths.measure(self.screen, g))
    }

    pub fn resize(&mut self, line: &str) -> io::Result<Glyphs> {
        self.prompt_glyphs = self.glyphs(&self.prompt.text)?;
        self.glyphs(line)
    }

    // Conhost reflows previously painted physical rows when its buffer gets
    // narrower. Their old count/offset can no longer locate the prompt.
    fn previous_size(&mut self, info: &ScreenInfo) -> io::Result<(usize, usize)> {
        let original = (self.painted.len(), self.caret_row);
        if info.size.x >= self.buffer_width {
            return Ok(original);
        }
        let (mut rows, mut caret_row) = (0, 0);
        for (i, row) in self.painted.iter().enumerate() {
            let byte = if i == self.caret_row {
                self.caret_byte
            } else {
                0
            };
            let text = &row[..row.trim_end_matches(' ').len().max(byte)];
            let glyphs = Glyphs::new(text, |g| self.widths.measure(self.screen, g))?;
            let reflow = Layout::wrap(&glyphs, byte, info.size.x as usize);
            // An empty insertion row in our layout isn't text for the console to reflow.
            let mut height = reflow.rows.iter().filter(|r| !r.is_empty()).count().max(1);
            if i == self.caret_row {
                // Some hosts truncate instead. If the cursor did not move
                // with the text, keep the original footprint.
                if reflow.caret.1 != info.cursor.x as usize {
                    return Ok(original);
                }
                caret_row = rows + reflow.caret.0;
                height = height.max(reflow.caret.0 + 1);
            }
            rows += height;
        }
        Ok((rows, caret_row))
    }

    fn footprint(&mut self, info: &ScreenInfo) -> io::Result<std::ops::Range<i16>> {
        let (count, caret_row) = self.previous_size(info)?;
        let top = i32::from(info.cursor.y) - caret_row as i32;
        let bottom = (top + count as i32).min(i32::from(info.window.bottom) + 1);
        let top = top.clamp(i32::from(info.window.top), i32::from(info.window.bottom));
        Ok(top as i16..bottom as i16)
    }

    pub fn redraw(
        &mut self,
        line: &str,
        glyphs: &Glyphs,
        cursor: usize,
        candidates: &[String],
    ) -> io::Result<()> {
        self.paint(line, glyphs, cursor, None, candidates)
    }

    pub fn redraw_search(&mut self, query: &str, candidate: Option<&str>) -> io::Result<()> {
        let prompt = Prompt::parse(&format!("(reverse-i-search) '{query}': "), false);
        let prompt_glyphs = self.glyphs(&prompt.text)?;
        let line = candidate.unwrap_or("(no match)");
        let glyphs = self.glyphs(line)?;
        // Keep the caret by the query even when a long match wraps offscreen.
        self.paint(line, &glyphs, 0, Some((&prompt, &prompt_glyphs)), &[])
    }

    fn paint(
        &mut self,
        line: &str,
        glyphs: &Glyphs,
        cursor: usize,
        prompt_override: Option<(&Prompt, &Glyphs)>,
        candidates: &[String],
    ) -> io::Result<()> {
        let screen = self.screen;
        let mut info = screen.info()?;
        let width = usize::from(info.window.right.abs_diff(info.window.left)) + 1;
        let height = usize::from(info.window.bottom.abs_diff(info.window.top)) + 1;
        let footprint = self.footprint(&info)?;
        let (prompt, prompt_glyphs) = prompt_override.unwrap_or((self.prompt, &self.prompt_glyphs));
        let prompt_len = prompt.text.len();
        let layout = Layout::input(prompt_glyphs, glyphs, cursor, width);
        self.first = layout.first_visible(self.first, height);
        let input_count = layout.rows.len().min(height);
        let input_rows = &layout.rows[self.first..][..input_count];
        // Give the editable line priority. The list is part of the live view,
        // never allowed to grow past the viewport into scrollback.
        let completions = completion_rows(candidates, width, height - input_count, |name| {
            Glyphs::new(name, |g| self.widths.measure(screen, g))
        })?;
        let rows = (input_count + completions.len()) as i16;
        let mut top = footprint.start;
        for y in top.saturating_add(rows)..footprint.end {
            screen.erase_row(&info, y)?;
        }

        // Write each row explicitly: a full last column must not cause an
        // implicit newline (or scroll away our anchor at the buffer bottom).
        let _mode = ModeGuard::change(screen.0, |mode| {
            (mode | PROCESSED_OUTPUT) & !WRAP_AT_EOL_OUTPUT
        })?;
        let extra = rows - (info.window.bottom - top + 1);
        if extra > 0 {
            screen.position(Coord {
                x: info.window.left,
                y: info.window.bottom,
            })?;
            screen.write(&"\n".repeat(extra as usize))?;
            info = screen.info()?;
            top = info.cursor.y - (rows - 1);
        }
        self.caret_row = layout.caret.0 - self.first;
        self.buffer_width = info.size.x;
        self.painted.resize_with(rows as usize, String::new);
        for (offset, painted) in self.painted.iter_mut().enumerate() {
            let y = top + offset as i16;
            screen.position(Coord {
                x: info.window.left,
                y,
            })?;
            painted.clear();
            let mut prompt_cells = 0;
            let (text, cells) = if let Some(row) = input_rows.get(offset) {
                if row.start < prompt_len {
                    let range = row.start..row.end.min(prompt_len);
                    let (text, cells) = prompt_glyphs.row_text(&prompt.text, &range, width);
                    screen.write_prompt(prompt, range.start, text)?;
                    painted.push_str(text);
                    prompt_cells = cells;
                }
                let input =
                    row.start.saturating_sub(prompt_len)..row.end.saturating_sub(prompt_len);
                if offset == self.caret_row {
                    self.caret_byte = painted.len() + (cursor - input.start);
                }
                glyphs.row_text(line, &input, width)
            } else {
                completions[offset - input_count]
            };
            painted.push_str(text);
            // ConPTY can present a clear and a write as separate frames.
            // Overwrite in place, then clear only cells beyond the new text.
            screen.write(text)?;
            screen.erase_row_tail(&info, y, prompt_cells + cells)?;
        }
        screen.position(Coord {
            x: info.window.left + layout.caret.1 as i16,
            y: top + self.caret_row as i16,
        })
    }

    pub fn finish(&mut self, line: &str, suffix: &str) -> io::Result<()> {
        let screen = self.screen;
        let info = screen.info()?;
        let footprint = self.footprint(&info)?;
        let top = footprint.start;
        for y in footprint {
            screen.erase_row(&info, y)?;
        }
        screen.position(Coord {
            x: info.window.left,
            y: top,
        })?;
        // Echo the full command once, including portions above/below the view.
        let _mode = ModeGuard::change(screen.0, |mode| {
            (mode | PROCESSED_OUTPUT | WRAP_AT_EOL_OUTPUT) & !DISABLE_NEWLINE_AUTO_RETURN
        })?;
        screen.write_prompt(self.prompt, 0, &self.prompt.text)?;
        screen.write(line)?;
        screen.write(suffix)?;
        if screen.info()?.cursor.x != 0
            || (self.prompt.text.is_empty() && line.is_empty() && suffix.is_empty())
        {
            screen.write("\r\n")?;
        }
        Ok(())
    }
}

fn completion_rows(
    candidates: &[String],
    width: usize,
    available: usize,
    mut glyphs: impl FnMut(&str) -> io::Result<Glyphs>,
) -> io::Result<Vec<(&str, usize)>> {
    let mut rows = Vec::new();
    if available == 0 {
        return Ok(rows);
    }
    for name in candidates {
        let glyphs = glyphs(name)?;
        // Wrapping reserves a caret row after an exact fit. Candidates
        // don't have a caret, so don't show that empty row.
        for row in Layout::wrap(&glyphs, 0, width).rows {
            if row.is_empty() {
                continue;
            }
            if rows.len() == available {
                let cells = width.min(3);
                *rows.last_mut().unwrap() = (&"..."[..cells], cells);
                return Ok(rows);
            }
            rows.push(glyphs.row_text(name, &row, width));
        }
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::console::Rect;

    #[test]
    fn completion_rows_wrap_and_leave_room_for_the_input() {
        let candidates = ["abcd", "efghij", "k"].map(String::from);
        let rows = |available| {
            completion_rows(&candidates, 4, available, |text| {
                Glyphs::new(text, |_| unreachable!("ASCII fixture"))
            })
            .unwrap()
        };
        assert!(rows(0).is_empty());
        assert_eq!(rows(1), [("...", 3)]);
        assert_eq!(rows(3), [("abcd", 4), ("efgh", 4), ("...", 3)]);
        assert_eq!(rows(4), [("abcd", 4), ("efgh", 4), ("ij", 2), ("k", 1)]);
    }

    #[test]
    fn locates_all_old_rows_after_scroll_and_buffer_reflow() {
        let prompt = Prompt::parse("> ", false);
        let screen = Screen(std::ptr::null_mut()); // ASCII layout never probes the console.
        let mut view = InputView::new(&prompt, &screen).unwrap();
        view.buffer_width = 8;
        view.painted = vec!["> abcdef".into(), "ghijkl".into()];
        view.caret_row = 1;
        view.caret_byte = 5;
        let mut info = ScreenInfo {
            size: Coord { x: 8, y: 20 },
            cursor: Coord { x: 5, y: 12 },
            attributes: 0,
            window: Rect {
                left: 0,
                right: 7,
                top: 10,
                bottom: 15,
            },
            maximum_window_size: Coord { x: 8, y: 6 },
        };
        assert_eq!(view.footprint(&info).unwrap(), 11..13);
        info.size.x = 4;
        info.window.right = 3;
        info.cursor = Coord { x: 1, y: 14 };
        assert_eq!(view.footprint(&info).unwrap(), 11..15);
    }
}
