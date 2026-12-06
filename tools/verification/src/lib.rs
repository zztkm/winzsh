// Compile the production row algorithm, not a second copy or a mock of it.
#[cfg(any(test, kani))]
#[path = "../../../src/console/layout/rows.rs"]
mod rows;

#[cfg(any(test, kani))]
mod checks {
    use super::rows::Layout;

    #[cfg(test)]
    fn check_row(layout: &Layout, cells: &[(usize, usize)], i: usize, cursor: usize, width: usize) {
        let span = &layout.rows[i];
        if i == 0 {
            assert!(span.start == 0);
        } else {
            assert!(span.start == layout.rows[i - 1].end);
        }
        assert!(span.start <= span.end);

        // Check the finished partition, not a second incremental row-packer.
        let (mut occupied, mut preceding) = (0u128, 0u128);
        let (mut found_start, mut next, mut oversized, mut count) = (false, None, false, 0);
        for &(byte, cols) in cells {
            found_start |= byte == span.start;
            if byte == span.end {
                next = Some(cols);
            }
            if span.contains(&byte) {
                count += 1;
                oversized |= cols > width;
                occupied += cols.min(width) as u128;
                if byte < cursor {
                    preceding += cols.min(width) as u128;
                }
            }
        }
        assert!(found_start && next.is_some());
        assert!(occupied <= width as u128);
        assert!(!oversized || count == 1);
        let end = cells.last().unwrap().0;
        if i + 1 == layout.rows.len() {
            assert!(span.end == end);
        } else {
            assert!(count > 0);
            assert!(occupied == width as u128 || occupied + next.unwrap() as u128 > width as u128);
        }
        if i == layout.caret.0 {
            assert!(span.contains(&cursor) || (i + 1 == layout.rows.len() && cursor == end));
            assert!(layout.caret.1 as u128 == preceding);
            assert!(layout.caret.1 < width);
        }
    }

    fn check_viewport(layout: &Layout, height: usize, previous: usize, other: usize) {
        let row = layout.caret.0;
        let total = layout.rows.len();
        let feasible =
            |top| top <= row && row - top < height && (top == 0 || total - top >= height);
        let actual = layout.first_visible(previous, height);
        assert!(feasible(actual));
        // For every feasible alternative, the chosen top must require no more scrolling.
        if feasible(other) {
            assert!(previous.abs_diff(actual) <= previous.abs_diff(other));
        }
    }

    #[cfg(kani)]
    #[kani::proof]
    fn cell_step_preserves_row_budget() {
        let width = kani::any::<usize>();
        let col = kani::any::<usize>();
        let cells = kani::any::<usize>();
        let at_start = kani::any::<bool>();
        kani::assume(width != 0 && col <= width);
        kani::cover!(
            col == width && cells == 0 && !at_start,
            "end sentinel after an exact fit"
        );
        kani::cover!(
            col == 0 && cells == usize::MAX && cells > width && at_start,
            "oversized glyph"
        );
        kani::cover!(
            cells == usize::MAX && col > 0 && col < width,
            "sum would overflow usize"
        );

        let (wraps, occupied) = super::rows::place_cell(col, at_start, cells, width);
        // Express the rule using the full sum in a wider type, not subtraction.
        let fits = col as u128 + cells as u128 <= width as u128;
        let alone = col == 0 && at_start;
        assert!(
            wraps == (col == width || (!fits && !alone)),
            "wrap decision"
        );
        assert!(occupied <= width, "row capacity");
        let displayed = if cells > width { width } else { cells } as u128;
        let kept = if wraps { 0 } else { col } as u128;
        assert!(occupied as u128 == kept + displayed, "occupied cells");
    }

    #[cfg(kani)]
    #[kani::proof]
    #[kani::unwind(6)]
    fn viewport_keeps_caret_visible_with_minimal_scroll() {
        let count = usize::from(kani::any::<u8>());
        let row = usize::from(kani::any::<u8>());
        let height = kani::any::<usize>();
        kani::assume((1..=5).contains(&count) && row < count && height != 0);
        let layout = Layout {
            rows: vec![0..0; count],
            caret: (row, 0),
        };
        kani::cover!(
            row == count - 1 && height == 1 && row != 0,
            "scroll to last row"
        );
        check_viewport(&layout, height, kani::any(), kani::any());
    }

    #[test]
    fn representative_row_sequences() {
        for cells in [
            &[(0, 0)][..],
            &[(0, 1), (1, 2), (4, 0), (6, 0)],
            &[(0, 0), (2, usize::MAX), (6, 2), (9, 0)],
            &[(0, 2), (2, 2), (4, 2), (6, 0)],
        ] {
            for width in 1..=4 {
                for &(cursor, _) in cells {
                    let layout = Layout::from_cells(cells.iter().copied(), cursor, width);
                    assert!(!layout.rows.is_empty() && layout.rows.len() <= cells.len());
                    assert!(layout.caret.0 < layout.rows.len());
                    for i in 0..layout.rows.len() {
                        check_row(&layout, cells, i, cursor, width);
                    }
                    for height in [1, 2, 5] {
                        for previous in [0, 2, usize::MAX] {
                            for other in 0..layout.rows.len() {
                                check_viewport(&layout, height, previous, other);
                            }
                        }
                    }
                }
            }
        }
    }
}
