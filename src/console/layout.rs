use std::{
    ffi::{c_char, c_void},
    io,
    ops::Range,
};

// Use the Unicode grapheme break iterator supplied with Windows 11.
#[link(name = "icu")]
unsafe extern "C" {
    fn ubrk_open(
        kind: i32,
        locale: *const c_char,
        text: *const u16,
        len: i32,
        status: *mut i32,
    ) -> *mut c_void;
    fn ubrk_next(iter: *mut c_void) -> i32;
    fn ubrk_close(iter: *mut c_void);
}

struct Breaks(*mut c_void);

impl Drop for Breaks {
    fn drop(&mut self) {
        unsafe { ubrk_close(self.0) };
    }
}

// (UTF-8 start, display cells) for each grapheme, followed by an end sentinel.
// Use the same boundaries for editing and layout, including after an insertion
// that joins the surrounding text into a single grapheme.
#[derive(Debug)]
pub(super) struct Glyphs(Vec<(usize, usize)>);

impl Glyphs {
    pub fn new(text: &str, mut measure: impl FnMut(&str) -> io::Result<usize>) -> io::Result<Self> {
        let mut cells = Vec::new();
        if text.is_ascii() {
            cells.extend((0..text.len()).map(|i| (i, 1)));
        } else {
            let utf16: Vec<_> = text.encode_utf16().collect();
            let len = i32::try_from(utf16.len()).map_err(|_| io::Error::other("input too long"))?;
            let mut status = 0;
            // UBRK_CHARACTER; utf16 remains live until we close the iterator.
            let iter =
                Breaks(unsafe { ubrk_open(0, c"root".as_ptr(), utf16.as_ptr(), len, &mut status) });
            if iter.0.is_null() || status > 0 {
                return Err(io::Error::other(format!("ICU grapheme iterator: {status}")));
            }
            let mut boundary = unsafe { ubrk_next(iter.0) };
            let (mut start, mut units) = (0, 0);
            for (i, ch) in text.char_indices() {
                units += ch.len_utf16() as i32;
                if units == boundary {
                    let end = i + ch.len_utf8();
                    let cluster = &text[start..end];
                    cells.push((
                        start,
                        if cluster.is_ascii() {
                            cluster.len()
                        } else {
                            measure(cluster)?
                        },
                    ));
                    start = end;
                    boundary = unsafe { ubrk_next(iter.0) };
                }
            }
        }
        cells.push((text.len(), 0));
        Ok(Self(cells))
    }

    pub fn shift(&self, byte: usize, by: isize) -> usize {
        let i = self.0.partition_point(|&(start, _)| start < byte);
        self.0[i.saturating_add_signed(by).min(self.0.len() - 1)].0
    }

    pub fn row_text<'a>(&self, line: &'a str, row: &Range<usize>, width: usize) -> &'a str {
        let i = self.0.partition_point(|&(byte, _)| byte < row.start);
        // The whole grapheme cannot fit even on its own row. Never send
        // overflowing text to WriteConsoleW with automatic wrapping disabled.
        if !row.is_empty() && self.0[i].1 > width {
            "?"
        } else {
            &line[row.clone()]
        }
    }
}

pub(super) struct Layout {
    pub rows: Vec<Range<usize>>,
    pub caret: (usize, usize), // row, column
}

impl Layout {
    pub fn wrap(glyphs: &Glyphs, cursor: usize, width: usize) -> Self {
        Self::from_cells(glyphs.0.iter().copied(), cursor, width)
    }

    // Row offsets refer to prompt + line, but keep the grapheme boundary
    // between the read-only prompt and the independently editable command.
    pub fn input(prompt: &Glyphs, line: &Glyphs, cursor: usize, width: usize) -> Self {
        let (&(len, _), prefix) = prompt.0.split_last().unwrap();
        let cells = prefix
            .iter()
            .copied()
            .chain(line.0.iter().map(|&(byte, cells)| (len + byte, cells)));
        Self::from_cells(cells, len + cursor, width)
    }

    fn from_cells(
        cells: impl Iterator<Item = (usize, usize)>,
        cursor: usize,
        width: usize,
    ) -> Self {
        let mut rows = Vec::new();
        let mut caret = (0, 0);
        let (mut start, mut col, mut end) = (0, 0, 0);
        for (byte, cells) in cells {
            end = byte;
            // The sentinel also wraps after an exact fit: the insertion point
            // needs a cell of its own even if there's no more text to display.
            if col == width || (col + cells > width && (col != 0 || start != byte)) {
                rows.push(start..byte);
                start = byte;
                col = 0;
            }
            if byte == cursor {
                caret = (rows.len(), col);
            }
            col += cells.min(width);
        }
        rows.push(start..end);
        Self { rows, caret }
    }

    pub fn first_visible(&self, previous: usize, height: usize) -> usize {
        previous
            .clamp((self.caret.0 + 1).saturating_sub(height), self.caret.0)
            .min(self.rows.len().saturating_sub(height))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyphs(line: &str) -> Glyphs {
        Glyphs::new(line, |cluster| {
            Ok(match cluster {
                "日" | "本" | "語" | "か\u{3099}" | "👩‍💻" => 2,
                "é" | "e\u{301}" => 1,
                _ => panic!("unexpected grapheme {cluster:?}"),
            })
        })
        .unwrap()
    }

    #[test]
    fn wraps_before_a_wide_glyph_without_splitting_the_command() {
        let line = "ab日本é";
        let display = format!(">{line}");
        let prompt = glyphs(">");
        let glyphs = glyphs(line);
        // The prompt takes one cell. After 'ab', only one column remains.
        for (prefix, caret) in [
            ("", (0, 1)),
            ("a", (0, 2)),
            ("ab", (1, 0)),
            ("ab日", (1, 2)),
            ("ab日本", (2, 0)),
            (line, (2, 1)),
        ] {
            let layout = Layout::input(&prompt, &glyphs, prefix.len(), 4);
            let rows: Vec<_> = layout.rows.iter().map(|r| &display[r.clone()]).collect();
            assert_eq!(rows, [">ab", "日本", "é"]);
            assert_eq!(layout.caret, caret, "{prefix}");
        }
    }

    #[test]
    fn long_prompt_wraps_even_before_typing() {
        let display = "abc日本> ";
        let prompt = glyphs(display);
        let line = glyphs("");
        for (width, expected, caret) in [
            (10, vec![display], (0, 9)),
            (9, vec![display, ""], (1, 0)),
            (4, vec!["abc", "日本", "> "], (2, 2)),
            (3, vec!["abc", "日", "本>", " "], (3, 1)),
        ] {
            let layout = Layout::input(&prompt, &line, 0, width);
            let rows: Vec<_> = layout.rows.iter().map(|r| &display[r.clone()]).collect();
            assert_eq!(rows, expected);
            assert_eq!(layout.caret, caret);
        }
        let layout = Layout::input(&prompt, &glyphs("日a"), "日".len(), 4);
        assert_eq!(layout.caret, (3, 0));
        assert_eq!(layout.first_visible(0, 2), 2);
    }

    #[test]
    fn editing_and_wrapping_use_whole_graphemes() {
        let line = "か\u{3099}e\u{301}👩‍💻";
        let glyphs = glyphs(line);
        let kana = "か\u{3099}".len();
        let emoji = kana + "e\u{301}".len();
        assert_eq!(glyphs.shift(0, 1), kana);
        assert_eq!(glyphs.shift("か".len(), 0), kana);
        assert_eq!(glyphs.shift(line.len(), -1), emoji);
        assert_eq!(glyphs.shift(line.len(), -10), 0);
        assert_eq!(glyphs.shift(0, 10), line.len());
        let layout = Layout::wrap(&glyphs, emoji, 3);
        assert_eq!(layout.rows, [0..emoji, emoji..line.len()]);
        assert_eq!(layout.caret, (1, 0));
    }

    #[test]
    fn exact_fit_reserves_a_caret_cell_and_resize_rewraps() {
        let glyphs = glyphs("abc日本語");
        let end = "abc日本語".len();
        let narrow = Layout::wrap(&glyphs, end, 3);
        assert_eq!(narrow.caret, (3, 2));
        assert_eq!(narrow.first_visible(0, 2), 2);
        let home = Layout::wrap(&glyphs, 0, 3);
        assert_eq!(home.first_visible(2, 2), 0);
        let wide = Layout::wrap(&glyphs, end, 9);
        assert_eq!(wide.rows, [0..end, end..end]);
        assert_eq!(wide.caret, (1, 0));
        assert_eq!(wide.first_visible(2, 2), 0);
    }

    #[test]
    fn a_one_column_window_keeps_the_buffer_intact() {
        let line = "日a";
        let glyphs = glyphs(line);
        let layout = Layout::wrap(&glyphs, line.len(), 1);
        let displayed: Vec<_> = layout
            .rows
            .iter()
            .map(|r| glyphs.row_text(line, r, 1))
            .collect();
        assert_eq!(displayed, ["?", "a", ""]);
        assert_eq!(layout.caret, (2, 0));
    }
}
