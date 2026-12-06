use std::io;

use super::layout::Glyphs;

pub(super) struct HistorySearch<'a> {
    history: &'a [String],
    query: String,
    selected: Option<usize>,
}

impl<'a> HistorySearch<'a> {
    pub fn new(history: &'a [String]) -> Self {
        Self {
            history,
            query: String::new(),
            selected: history.len().checked_sub(1),
        }
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn selected(&self) -> Option<&'a str> {
        self.selected.map(|i| self.history[i].as_str())
    }

    pub fn older(&mut self, mut repeats: u16) {
        let Some(mut current) = self.selected.filter(|_| repeats > 0) else {
            return;
        };
        let history = self.history;
        for i in matching(&self.query, &history[..current]) {
            // Don't make a keypress appear to do nothing on another copy.
            if history[i] != history[current] {
                current = i;
                repeats -= 1;
                if repeats == 0 {
                    break;
                }
            }
        }
        self.selected = Some(current);
    }

    pub fn push(&mut self, ch: char, repeats: u16) {
        self.query
            .extend(std::iter::repeat_n(ch, usize::from(repeats)));
        self.refresh();
    }

    pub fn backspace(&mut self, repeats: u16) -> io::Result<()> {
        if self.query.is_empty() || repeats == 0 {
            return Ok(());
        }
        // Editing needs grapheme boundaries, not display widths.
        let glyphs = Glyphs::new(&self.query, |_| Ok(1))?;
        self.query
            .truncate(glyphs.shift(self.query.len(), -(repeats as isize)));
        self.refresh();
        Ok(())
    }

    fn refresh(&mut self) {
        self.selected = matching(&self.query, self.history).next();
    }
}

fn matching(query: &str, history: &[String]) -> impl Iterator<Item = usize> {
    let query: Vec<_> = query.chars().flat_map(char::to_lowercase).collect();
    history
        .iter()
        .enumerate()
        .rev()
        .filter_map(move |(i, line)| {
            let mut chars = line.chars().flat_map(char::to_lowercase);
            query.iter().all(|q| chars.any(|ch| ch == *q)).then_some(i)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_in_order_ignoring_case() {
        let history =
            ["Cargo test --locked", "locked test cargo", "echo É 日本語"].map(String::from);
        assert_eq!(matching("CTL", &history).collect::<Vec<_>>(), [0]);
        assert_eq!(matching("é日語", &history).collect::<Vec<_>>(), [2]);
        assert_eq!(matching("語日", &history).next(), None);
    }

    #[test]
    fn visits_older_matches_then_restarts_after_editing_the_query() {
        let history = ["echo old", "echo new", "echo new", "git status"].map(String::from);
        let mut search = HistorySearch::new(&history);
        assert_eq!(search.selected(), Some("git status"));
        search.older(2);
        assert_eq!(search.selected(), Some("echo old"));
        search.backspace(1).unwrap();
        assert_eq!(search.selected(), Some("echo old"));
        search.push('e', 1);
        assert_eq!(search.selected(), Some("echo new"));
        search.older(1);
        assert_eq!(search.selected(), Some("echo old"));
        search.older(1);
        assert_eq!(search.selected(), Some("echo old"));
        search.push('?', 1);
        assert_eq!(search.selected(), None);
        search.older(1);
        assert_eq!(search.selected(), None);
        search.backspace(1).unwrap();
        assert_eq!(search.selected(), Some("echo new"));
    }

    #[test]
    fn backspace_removes_whole_graphemes() {
        let history = ["echo 日👩‍💻か\u{3099}", "echo other"].map(String::from);
        let mut search = HistorySearch::new(&history);
        for ch in "日👩‍💻か\u{3099}".chars() {
            search.push(ch, 1);
        }
        assert_eq!(search.selected(), Some(history[0].as_str()));
        search.backspace(2).unwrap();
        assert_eq!(search.query(), "日");
        search.backspace(1).unwrap();
        assert_eq!(search.selected(), Some("echo other"));
        assert_eq!(HistorySearch::new(&[]).selected(), None);
    }
}
