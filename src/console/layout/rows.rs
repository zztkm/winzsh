//! Row packing after grapheme segmentation and width measurement.
use std::ops::Range;

// Return (starts a new row, occupied cells after placement). The count is
// clamped only for an oversized grapheme, which is displayed on its own.
pub(crate) fn place_cell(col: usize, at_start: bool, cells: usize, width: usize) -> (bool, usize) {
    let wraps = col == width || (cells > width - col && (col != 0 || !at_start));
    let before = if wraps { 0 } else { col };
    (wraps, before + cells.min(width))
}

pub(crate) struct Layout {
    pub rows: Vec<Range<usize>>,
    pub caret: (usize, usize), // row, column
}

impl Layout {
    // Width is positive. Byte offsets start at zero, increase at each
    // grapheme boundary and end with a zero-width sentinel. The cursor is
    // one of those boundaries. A measured grapheme may exceed the row width.
    pub(crate) fn from_cells(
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
            let (wraps, occupied) = place_cell(col, start == byte, cells, width);
            if wraps {
                rows.push(start..byte);
                start = byte;
                col = 0;
            }
            if byte == cursor {
                caret = (rows.len(), col);
            }
            col = occupied;
        }
        rows.push(start..end);
        Self { rows, caret }
    }

    // The window has at least one row; keep the caret in the visible range.
    pub(crate) fn first_visible(&self, previous: usize, height: usize) -> usize {
        previous
            .clamp((self.caret.0 + 1).saturating_sub(height), self.caret.0)
            .min(self.rows.len().saturating_sub(height))
    }
}
