use super::{Coord, ModeGuard, PROCESSED_OUTPUT, Screen, WRAP_AT_EOL_OUTPUT};
use std::{collections::HashMap, io};

// Only probe on the row the editor owns and is about to repaint. Creating and
// closing even an *inactive* console screen buffer makes some ConPTY hosts
// replay the main screen from a lossy representation of its cells.
#[derive(Default)]
pub(super) struct Widths {
    cache: HashMap<String, usize>,
}

impl Widths {
    pub fn measure(&mut self, screen: &Screen, text: &str) -> io::Result<usize> {
        if let Some(&cells) = self.cache.get(text) {
            return Ok(cells);
        }
        let info = screen.info()?;
        let origin = Coord {
            x: info.window.left,
            y: info.cursor.y,
        };
        let cols = usize::from(info.window.right.abs_diff(origin.x)) + 1;
        // At most two cells per scalar, including on legacy hosts that paint
        // a ZWJ sequence as multiple glyphs. Don't write outside a horizontally
        // scrolled viewport, even if the underlying buffer has more room.
        let bound = text.chars().count() * 2;
        if bound >= cols && info.window.right < info.size.x - 1 {
            return Ok(bound);
        }
        let _mode = ModeGuard::change(screen.0, |m| (m | PROCESSED_OUTPUT) & !WRAP_AT_EOL_OUTPUT)?;
        screen.position(origin)?;
        let measured = screen.write(text).and_then(|()| screen.info());
        // Restore the caret even on an error. redraw/finish clears this row.
        screen.position(info.cursor)?;
        let end = measured?.cursor;
        let cells = usize::from(end.x.abs_diff(origin.x));
        if end.x == info.window.right && bound > cells {
            // A non-wrapping cursor sticks to the last cell. Don't cache a
            // clipped measurement as the intrinsic width after a resize.
            return Ok(bound);
        }
        self.cache.insert(text.into(), cells);
        Ok(cells)
    }
}
