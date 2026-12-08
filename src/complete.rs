use std::{collections::BTreeMap, fs, ops::Range, os::windows::fs::MetadataExt, path::Path};

use crate::{
    batch,
    exec::BUILTINS,
    state::{Shell, requires_explicit_interpreter},
    syntax::{
        Lexeme, Operator, Redirect, decode_word_prefix, explicit_path, leading_operator, lexemes,
        word_boundary,
    },
};

type Words = BTreeMap<String, (String, bool)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WordRole {
    CommandName,
    Argument,
    RedirectPath,
}

struct Target {
    span: Range<usize>,
    role: WordRole,
    prefix: String,
    quote: Option<char>,
}

fn target(line: &str, cursor: usize, shell: &Shell) -> Option<Target> {
    let mut span = cursor..cursor;
    let mut next_command_word = WordRole::CommandName;
    let mut needs_redirect_path = false;
    for (kind, range) in lexemes(line) {
        if range.start > cursor {
            break;
        }
        match kind {
            // At the end of an existing word, Tab still completes that word
            // even when an operator immediately follows it.
            Lexeme::Word if cursor <= range.end => {
                span = range;
                break;
            }
            Lexeme::Word if needs_redirect_path => needs_redirect_path = false,
            Lexeme::Word => next_command_word = WordRole::Argument,
            Lexeme::Operator(_) if cursor < range.end => return None,
            Lexeme::Operator(Operator::Redirect(_)) => needs_redirect_path = true,
            Lexeme::Operator(_) => {
                next_command_word = WordRole::CommandName;
                needs_redirect_path = false;
            }
            Lexeme::Comment => return None,
        }
    }
    let role = if needs_redirect_path {
        WordRole::RedirectPath
    } else {
        next_command_word
    };
    let raw = &line[span.start..cursor];
    let raw = if raw == "~" && !shell.home().is_empty() {
        "~\\"
    } else {
        raw
    };
    let (word, quote) = decode_word_prefix(raw).ok()?;
    Some(Target {
        span,
        role,
        prefix: shell.expand(&word)?,
        quote,
    })
}

fn needs_quote(ch: char) -> bool {
    word_boundary(ch) || matches!(ch, '$' | '#' | '\'' | '"')
}

fn push_quoted_literal(out: &mut String, word: &str, quote: char) {
    // Switch quotes for a literal that the current quote would interpret.
    // Adjacent quoted pieces still form one word.
    for ch in word.chars() {
        match (quote, ch) {
            ('\'', '\'') => out.push_str("'\"'\"'"),
            ('"', '$' | '"') => {
                out.push_str("\"'");
                out.push(ch);
                out.push_str("'\"");
            }
            _ => out.push(ch),
        }
    }
}

fn quote_literal(word: &str, quote: char) -> String {
    let mut out = String::with_capacity(word.len() + 2);
    out.push(quote);
    push_quoted_literal(&mut out, word, quote);
    out.push(quote);
    out
}

fn quote_word(word: &str) -> String {
    if word.starts_with('~') || word.chars().any(needs_quote) {
        quote_literal(word, '\'')
    } else {
        word.into()
    }
}

fn add(candidates: &mut Words, name: String, directory: bool) {
    if !name.chars().any(char::is_control) {
        candidates
            .entry(name.to_uppercase())
            .or_insert((name, directory));
    }
}

fn starts_with(name: &str, prefix: &str) -> bool {
    name.to_uppercase().starts_with(prefix)
}

fn command_ext(shell: &Shell, name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            !requires_explicit_interpreter(ext)
                && (batch::is_extension(ext)
                    || ext.eq_ignore_ascii_case("exe")
                    || ext.eq_ignore_ascii_case("com")
                    || shell.extensions().any(|e| e[1..].eq_ignore_ascii_case(ext)))
        })
}

fn is_command_file(entry: &fs::DirEntry) -> bool {
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

    // On Windows DirEntry metadata comes from the enumeration. Only reparse
    // points need a fresh lookup to follow the target as command resolution does.
    match entry.metadata() {
        Ok(meta) if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 => meta.is_file(),
        _ => entry.path().is_file(),
    }
}

fn common_prefix<'a>(left: &'a str, right: &str) -> &'a str {
    let len = left
        .chars()
        .zip(right.chars())
        .take_while(|(a, b)| a == b)
        .map(|(ch, _)| ch.len_utf8())
        .sum();
    &left[..len]
}

// Map a byte length in the uppercase key back to whole characters in the name.
fn folded_prefix(name: &str, mut len: usize) -> &str {
    let end = name
        .find(|ch: char| {
            let n = ch.to_uppercase().map(char::len_utf8).sum();
            let Some(rest) = len.checked_sub(n) else {
                return true;
            };
            len = rest;
            false
        })
        .unwrap_or(name.len());
    &name[..end]
}

fn extend_quoted_spelling(
    raw: &str,
    target: &Target,
    name: &str,
    quote: char,
    shell: &Shell,
) -> Option<String> {
    let rest = if let Some(rest) = name.strip_prefix(&target.prefix) {
        rest
    } else {
        let typed = target.prefix.to_uppercase();
        let prefix = folded_prefix(name, typed.len());
        if prefix.to_uppercase() != typed {
            return None;
        }
        &name[prefix.len()..]
    };
    let mut spelling = raw.to_owned();
    push_quoted_literal(&mut spelling, rest, quote);
    spelling.push(quote);
    // Appending directly after a variable can change the meaning of text
    // already typed (e.g. $NAME + abc would expand $NAMEabc instead).
    let (word, open_quote) = decode_word_prefix(&spelling).ok()?;
    if open_quote.is_some() {
        return None;
    }
    let value = shell.expand(&word)?;
    (value == name || value.to_uppercase() == name.to_uppercase()).then_some(spelling)
}

fn replace_word(
    line: &str,
    target: &Target,
    spelling: &str,
    append_space: bool,
) -> (String, usize) {
    let suffix = &line[target.span.end..];
    let next_operator = leading_operator(suffix).map(|(op, _)| op);
    let mut new = format!("{}{spelling}", &line[..target.span.start]);
    if append_space && (suffix.is_empty() || next_operator.is_some()) {
        new.push(' ');
    }
    let cursor = new.len();
    if !append_space
        && spelling == "2"
        && matches!(
            next_operator,
            Some(Operator::Redirect(Redirect::Output { .. }))
        )
    {
        // Keep 2 an argument rather than changing > or >> to a stderr
        // redirection. Leave the caret before the separator to keep typing.
        new.push(' ');
    }
    new.push_str(suffix);
    (new, cursor)
}

// Keep the original matches for the second Tab rather than searching again.
pub struct Candidates(Words);

impl Candidates {
    pub fn into_names(self) -> Vec<String> {
        // Sort by name, not by the separator appended to directories.
        let mut words: Vec<_> = self.0.into_iter().collect();
        words.sort_unstable_by(|(a, _), (b, _)| {
            a.trim_end_matches(['\\', '/'])
                .cmp(b.trim_end_matches(['\\', '/']))
        });
        words.into_iter().map(|(_, (name, _))| name).collect()
    }
}

pub enum NextTab {
    Complete,
    Show(Candidates),
    Listed(Vec<String>),
}

impl NextTab {
    pub fn listed(&self) -> &[String] {
        match self {
            Self::Listed(names) => names,
            _ => &[],
        }
    }
}

pub struct Completion {
    replacement: Option<(String, usize)>,
    next_tab: NextTab,
}

impl Completion {
    pub fn new(line: &str, cursor: usize, shell: &Shell) -> Option<Self> {
        let target = target(line, cursor, shell)?;
        let words = Self::word_candidates(&target, shell);
        let (first_key, (name, is_dir)) = words.first_key_value()?;
        if words.len() == 1 {
            return Some(Self {
                replacement: Some(replace_word(line, &target, &quote_word(name), !is_dir)),
                next_tab: NextTab::Complete,
            });
        }

        // The first and last sorted keys bound the prefix shared by all words.
        let last_key = words.last_key_value().unwrap().0;
        let common = folded_prefix(name, common_prefix(first_key, last_key).len());
        let comparable = if target.role == WordRole::CommandName && !explicit_path(&target.prefix) {
            common.strip_prefix(".\\").unwrap_or(common)
        } else {
            common
        };
        let comparable = comparable.to_uppercase();
        let typed = target.prefix.to_uppercase();
        let replacement =
            (comparable.len() > typed.len() && comparable.starts_with(&typed)).then(|| {
                let spelling = if let Some(quote) = target.quote {
                    extend_quoted_spelling(
                        &line[target.span.start..cursor],
                        &target,
                        common,
                        quote,
                        shell,
                    )
                    .unwrap_or_else(|| quote_literal(common, quote))
                } else {
                    quote_word(common)
                };
                let (new, mut cursor) = replace_word(line, &target, &spelling, false);
                if spelling.ends_with(['\'', '"']) {
                    cursor -= 1; // Keep typing inside a quoted partial path.
                }
                (new, cursor)
            });
        Some(Self {
            replacement,
            next_tab: NextTab::Show(Candidates(words)),
        })
    }

    fn word_candidates(target: &Target, shell: &Shell) -> Words {
        let prefix = &target.prefix;
        let mut candidates = BTreeMap::new();
        let command = target.role == WordRole::CommandName;
        let bare_command = command && !explicit_path(prefix);
        if bare_command {
            let folded = prefix.to_uppercase();
            for name in BUILTINS
                .iter()
                .copied()
                .chain(shell.aliases.keys().map(String::as_str))
                .chain(shell.functions.keys().map(String::as_str))
            {
                if starts_with(name, &folded) {
                    add(&mut candidates, name.into(), false);
                }
            }
            for dir in shell.path_dirs() {
                let Ok(entries) = fs::read_dir(dir) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let Ok(name) = entry.file_name().into_string() else {
                        continue;
                    };
                    // A suggested stem is a prefix of the full name. Reject
                    // unrelated entries before querying their file metadata.
                    if !starts_with(&name, &folded)
                        || !command_ext(shell, &name)
                        || !is_command_file(&entry)
                    {
                        continue;
                    }
                    let (stem, ext) = name.rsplit_once('.').unwrap();
                    let suggestion = if !stem.is_empty()
                        && !stem.ends_with(['.', ' '])
                        && Path::new(stem).extension().is_none()
                        && starts_with(stem, &folded)
                        && shell.extensions().any(|e| e[1..].eq_ignore_ascii_case(ext))
                    {
                        stem
                    } else {
                        &name
                    };
                    add(&mut candidates, suggestion.into(), false);
                }
            }
        }
        let split = prefix.rfind(['\\', '/', ':']).map_or(0, |i| i + 1);
        let (dir, partial) = prefix.split_at(split);
        let folded = partial.to_uppercase();
        let sep = if dir.ends_with('/') { '/' } else { '\\' };
        if let Ok(entries) = fs::read_dir(shell.path(dir)) {
            for entry in entries.flatten() {
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                if !starts_with(&name, &folded) {
                    continue;
                }
                let is_dir = entry.path().is_dir();
                if !is_dir && command && (bare_command || !command_ext(shell, &name)) {
                    continue;
                }
                let dir = if bare_command { ".\\" } else { dir };
                let candidate = if is_dir {
                    format!("{dir}{name}{sep}")
                } else {
                    format!("{dir}{name}")
                };
                add(&mut candidates, candidate, is_dir);
            }
        }
        candidates
    }

    pub fn apply(self, line: &mut String, cursor: &mut usize) -> NextTab {
        if let Some((new, pos)) = self.replacement {
            *line = new;
            *cursor = pos;
        }
        self.next_tab
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::alias_words;

    struct Temp(std::path::PathBuf);

    impl Temp {
        fn new() -> Self {
            let timestamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "winzsh-completion-{}-{timestamp}",
                std::process::id()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn candidates(line: &str, shell: &Shell) -> Vec<String> {
        let target = target(line, line.len(), shell).unwrap();
        Completion::word_candidates(&target, shell)
            .into_values()
            .map(|(name, is_dir)| replace_word(line, &target, &quote_word(&name), !is_dir).0)
            .collect()
    }

    fn apply(line: &str, mut cursor: usize, shell: &Shell) -> (String, usize, bool) {
        let completion = Completion::new(line, cursor, shell).unwrap();
        let mut result = line.to_owned();
        let next_tab = completion.apply(&mut result, &mut cursor);
        (result, cursor, !matches!(next_tab, NextTab::Complete))
    }

    #[test]
    fn offers_paths_for_listing_with_or_without_a_prefix_extension() {
        let dir = Temp::new();
        fs::create_dir(dir.0.join("voxel-box-card packs")).unwrap();
        fs::create_dir(dir.0.join("voxel-box")).unwrap();
        fs::write(dir.0.join("voxel-box-notes"), "").unwrap();
        let mut shell = Shell::new().unwrap();
        shell.cwd.clone_from(&dir.0);
        for input in ["cd vo", "cd voxel-box"] {
            let mut line = input.to_owned();
            let mut cursor = line.len();
            let completion = Completion::new(&line, cursor, &shell).unwrap();
            let NextTab::Show(list) = completion.apply(&mut line, &mut cursor) else {
                panic!("expected ambiguous completion for {input}");
            };
            assert_eq!(line, "cd voxel-box");
            assert_eq!(cursor, line.len());
            assert_eq!(
                list.into_names(),
                [r"voxel-box\", r"voxel-box-card packs\", "voxel-box-notes"]
            );
        }
    }

    #[test]
    fn every_builtin_is_offered_without_external_tools() {
        let mut shell = Shell::new().unwrap();
        shell.env.insert("PATH".into(), String::new());
        let all = candidates("", &shell);
        for name in BUILTINS {
            assert!(all.contains(&format!("{name} ")), "{name}");
        }
    }

    #[test]
    fn completes_function_names_but_does_not_evaluate_substitutions() {
        let dir = Temp::new();
        let mut shell = Shell::new().unwrap();
        shell.cwd.clone_from(&dir.0);
        shell.env.remove("PATH");
        shell
            .functions
            .insert("pick_repo".into(), Default::default());
        assert_eq!(candidates("pick", &shell), ["pick_repo "]);
        let line = r#"cd "$(touch unexpected; echo bin)""#;
        assert!(Completion::new(line, line.len(), &shell).is_none());
        assert!(!dir.0.join("unexpected").exists());
    }

    #[test]
    fn completes_commands_after_leading_stderr_redirections() {
        let mut shell = Shell::new().unwrap();
        shell.env.remove("PATH");
        let dir = Temp::new(); // No file or directory candidates.
        shell.cwd.clone_from(&dir.0);
        for prefix in ["2>NUL ", "2>>'error log' ", "echo x | 2>NUL "] {
            assert_eq!(
                candidates(&format!("{prefix}ech"), &shell),
                [format!("{prefix}echo ")]
            );
        }
        for prefix in ["x2>out ", "'2'>out ", "2 >out "] {
            assert_eq!(
                target(&format!("{prefix}ech"), prefix.len() + 3, &shell)
                    .unwrap()
                    .role,
                WordRole::Argument
            );
        }
    }

    #[test]
    fn does_not_complete_at_redirection_operators() {
        let dir = Temp::new();
        for name in ["21.txt", "22.txt", "out.log"] {
            fs::write(dir.0.join(name), "").unwrap();
        }
        let mut shell = Shell::new().unwrap();
        shell.cwd.clone_from(&dir.0);
        for op in [">", ">>", "2>", "2>>", "<"] {
            let line = format!("echo {op} out");
            for cursor in "echo ".len().."echo ".len() + op.len() {
                assert!(
                    Completion::new(&line, cursor, &shell).is_none(),
                    "{line:?} at {cursor}"
                );
            }
            assert_eq!(apply(&line, line.len(), &shell).0, format!("{line}.log "));
        }
    }

    #[test]
    fn shared_prefix_two_stays_separate_from_stdout_redirection() {
        let dir = Temp::new();
        for name in ["21.txt", "22.txt"] {
            fs::write(dir.0.join(name), "").unwrap();
        }
        let mut shell = Shell::new().unwrap();
        shell.cwd.clone_from(&dir.0);
        for op in [">", ">>"] {
            let line = format!("echo ''{op}out");
            assert_eq!(
                apply(&line, "echo ''".len(), &shell),
                (format!("echo 2 {op}out"), "echo 2".len(), true)
            );
        }
    }

    #[test]
    fn extends_only_the_shared_part_of_command_names() {
        let dir = Temp::new();
        let mut shell = Shell::new().unwrap();
        shell.cwd.clone_from(&dir.0);
        shell.env.remove("PATH");
        for name in ["deploy-local", "Deploy-logs"] {
            shell
                .aliases
                .insert(name.into(), ("pwd".into(), alias_words("pwd").unwrap()));
        }
        let (line, cursor, wait) = apply("de", 2, &shell);
        assert_eq!((line.as_str(), cursor, wait), ("deploy-lo", 9, true));
        for input in ["deploy-lo", "deploy-LO"] {
            assert_eq!(
                apply(input, input.len(), &shell),
                (input.into(), input.len(), true)
            );
        }
        assert_eq!(
            apply("deploy-loc", 10, &shell),
            ("deploy-local ".into(), 13, false)
        );
    }

    #[test]
    fn extends_a_quoted_path_without_consuming_the_next_token() {
        let dir = Temp::new();
        fs::create_dir(dir.0.join("日本 語-a")).unwrap();
        fs::write(dir.0.join("日本 語-b"), "").unwrap();
        let mut shell = Shell::new().unwrap();
        shell.cwd.clone_from(&dir.0);
        let input = r#"echo "日本old" | pwd"#;
        let (mut line, mut cursor, wait) = apply(input, "echo \"日本".len(), &shell);
        assert!(wait);
        assert_eq!(line, r#"echo "日本 語-" | pwd"#);
        assert_eq!(&line[cursor..], r#"" | pwd"#);
        line.insert(cursor, 'a');
        cursor += 1;
        let (line, cursor, wait) = apply(&line, cursor, &shell);
        assert!(!wait);
        assert_eq!(line, r"echo '日本 語-a\' | pwd");
        assert_eq!(&line[cursor..], " | pwd");
    }

    #[test]
    fn keeps_the_caret_inside_quotes_even_if_the_common_prefix_needs_no_quoting() {
        let dir = Temp::new();
        for name in ["Project data", "Project-notes"] {
            fs::write(dir.0.join(name), "").unwrap();
        }
        let mut shell = Shell::new().unwrap();
        shell.cwd.clone_from(&dir.0);
        for quote in ['\'', '"'] {
            let input = format!("cat {quote}Pro");
            let (mut line, cursor, wait) = apply(&input, input.len(), &shell);
            assert!(wait);
            assert_eq!(line, format!("cat {quote}Project{quote}"));
            assert_eq!(cursor, "cat 'Project".len());
            line.insert_str(cursor, " da");
            assert_eq!(
                apply(&line, cursor + " da".len(), &shell).0,
                "cat 'Project data' "
            );
        }
    }

    #[test]
    fn preserves_the_typed_spelling_of_a_quoted_partial_path() {
        let dir = Temp::new();
        for name in ["report-local", "report-logs"] {
            fs::write(dir.0.join(name), "").unwrap();
        }
        let mut shell = Shell::new().unwrap();
        shell.cwd.clone_from(&dir.0);
        for (raw, quote) in [
            (r#""re"#, '"'),
            ("'re", '\''),
            (r#"re""#, '"'),
            (r#""RE"#, '"'),
        ] {
            let input = format!("echo {raw}");
            let expected = format!("{input}port-lo{quote}");
            let cursor = expected.len() - 1;
            assert_eq!(apply(&input, input.len(), &shell), (expected, cursor, true));
        }
    }

    #[test]
    fn does_not_append_characters_to_an_expanded_variable_name() {
        let mut shell = Shell::new().unwrap();
        shell.env.insert("STEM".into(), "report".into());
        shell.env.remove("STEMING");
        let input = r#"echo "$STEM"#;
        let target = target(input, input.len(), &shell).unwrap();
        assert_eq!(target.prefix, "report");
        assert_eq!(
            extend_quoted_spelling(r#""$STEM"#, &target, "reportING", '"', &shell),
            None
        );
    }

    #[test]
    fn does_not_complete_in_comments_or_when_no_paths_match() {
        let dir = Temp::new();
        fs::write(dir.0.join("report.txt"), "").unwrap();
        let mut shell = Shell::new().unwrap();
        shell.cwd.clone_from(&dir.0);
        for input in ["echo # rep", "echo no-match"] {
            assert!(Completion::new(input, input.len(), &shell).is_none());
        }
    }

    #[test]
    fn midword_completion_consumes_the_quoted_suffix_but_not_the_next_token() {
        let dir = Temp::new();
        fs::write(dir.0.join("prefix with spaces"), "").unwrap();
        let mut shell = Shell::new().unwrap();
        shell.cwd.clone_from(&dir.0);
        for line in [
            "echo pre\"suffix with spaces\" | pwd",
            "echo \"presuffix with spaces\" | pwd",
            "echo preexisting | pwd",
        ] {
            let cursor = line.find("pre").unwrap() + "pre".len();
            let (result, cursor, wait) = apply(line, cursor, &shell);
            assert!(!wait);
            assert_eq!(result, "echo 'prefix with spaces' | pwd");
            assert_eq!(&result[cursor..], " | pwd");
        }
    }

    proptest::proptest! {
        #[test]
        fn completion_quotes_a_nonempty_value_as_exactly_one_literal(
            chars in proptest::collection::vec(
                proptest::prop_oneof![
                    proptest::sample::select(" \\/\"'~$#<>&|;\t".chars().collect::<Vec<_>>()),
                    proptest::arbitrary::any::<char>(),
                ],
                1..64,
            )
        ) {
            let value: String = chars.into_iter().collect();
            for quoted in [quote_word(&value), quote_literal(&value, '\''), quote_literal(&value, '"')] {
                let words = alias_words(&quoted).unwrap();
                proptest::prop_assert_eq!(words.len(), 1);
                proptest::prop_assert_eq!(
                    words[0].expand(r"C:\Unexpected home", |_| panic!("literal must not expand")).unwrap(),
                    value.as_str()
                );
            }
        }
    }

    #[test]
    fn escapes_completion_as_one_literal_word() {
        let value = r#".\日本 語\a'$NAME&b\"#;
        let quoted = quote_word(value);
        assert_eq!(
            alias_words(&quoted).unwrap()[0]
                .expand("", |_| panic!())
                .unwrap(),
            value
        );
    }

    #[test]
    fn expands_home_for_path_completion_but_keeps_quoted_tilde_literal() {
        let mut shell = Shell::new().unwrap();
        shell.env.insert("HOME".into(), r"C:\My Home".into());
        let prefix = |line: &str| target(line, line.len(), &shell).unwrap().prefix;
        assert_eq!(prefix(r"cd ~"), r"C:\My Home\");
        assert_eq!(prefix(r"cd ~\do"), r"C:\My Home\do");
        assert_eq!(prefix(r"cd '~\do"), r"~\do");
        assert_eq!(quote_word(r"~\doc"), r"'~\doc'");
    }

    #[test]
    fn completes_batch_commands_with_or_without_extensions() {
        let root = Temp::new();
        fs::create_dir(root.0.join("bin")).unwrap();
        fs::create_dir(root.0.join("bin/test-folder.exe")).unwrap();
        for name in [
            "test-pi.CmD",
            "test-job.BAT",
            "test-ps.PS1",
            "test-two.parts.cmd",
        ] {
            fs::write(root.0.join("bin").join(name), "").unwrap();
        }

        let mut shell = Shell::new().unwrap();
        shell.cwd.clone_from(&root.0);
        shell.env.insert("PATH".into(), "bin".into());
        shell.env.insert("PATHEXT".into(), ".CMD;.PS1".into());
        assert_eq!(candidates("test-p", &shell), ["test-pi "]);
        assert_eq!(candidates("test-pi.c", &shell), ["test-pi.CmD "]);
        assert_eq!(candidates("test-j", &shell), ["test-job.BAT "]);
        assert!(candidates("test-ps", &shell).is_empty());
        assert!(candidates("test-f", &shell).is_empty());
        assert_eq!(candidates("TEST-T", &shell), ["test-two.parts.cmd "]);
        assert_eq!(candidates(r".\bin\test-p", &shell), [r".\bin\test-pi.CmD "]);
        assert_eq!(
            candidates(r".\bin\test-j", &shell),
            [r".\bin\test-job.BAT "]
        );
    }

    #[test]
    fn completes_path_files_in_order_without_caching_and_checks_link_targets() {
        let root = Temp::new();
        let bin = root.0.join("bin");
        let later = root.0.join("later");
        fs::create_dir(&bin).unwrap();
        fs::create_dir(&later).unwrap();
        fs::create_dir(root.0.join("dir")).unwrap();
        let junction = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/j", r"bin\work-junction.exe", "dir"])
            .current_dir(&root.0)
            .output()
            .unwrap();
        assert!(junction.status.success(), "{junction:?}");

        let mut shell = Shell::new().unwrap();
        shell.cwd.clone_from(&root.0);
        shell.env.insert("PATH".into(), "bin;later".into());
        shell.env.insert("PATHEXT".into(), ".EXE".into());
        let first = bin.join("work-alpha.EXE");
        fs::write(&first, "").unwrap();
        fs::write(later.join("work-ALPHA.EXE"), "").unwrap();
        assert_eq!(candidates("work-", &shell), ["work-alpha "]);
        let link = bin.join("work-link.exe");
        match std::os::windows::fs::symlink_file(&first, &link) {
            Ok(()) => assert_eq!(candidates("work-", &shell), ["work-alpha ", "work-link "]),
            Err(e) => assert_eq!(e.raw_os_error(), Some(1314), "{e}"), // privilege not held
        }
        fs::remove_file(&first).unwrap();
        fs::write(bin.join("work-beta.exe"), "").unwrap();
        // The first hit changed, the new file is visible, and a dangling link
        // (where symlink creation is allowed) must not be offered.
        assert_eq!(candidates("work-", &shell), ["work-ALPHA ", "work-beta "]);
    }

    #[test]
    fn classifies_the_word_at_the_caret_without_requiring_valid_syntax() {
        use WordRole::{Argument, CommandName, RedirectPath};

        let shell = Shell::new().unwrap();
        let cases = [
            ("2>^", Some((RedirectPath, "", ""))),
            ("2>er^ror echo", Some((RedirectPath, "er", "error"))),
            ("2>err ^ech", Some((CommandName, "", "ech"))),
            ("echo ^2>>out", None),
            ("echo 2^>>out", None),
            ("echo 2>^>out", None),
            ("echo 2>>^out", Some((RedirectPath, "", "out"))),
            ("echo x2^>out", Some((Argument, "x2", "x2"))),
            ("echo |^", Some((CommandName, "", ""))),
            ("echo ^# comment", None),
            ("echo path#^name", Some((Argument, "path#", "path#name"))),
            (
                r#"echo "日>^本 | x"#,
                Some((Argument, "日>", r#""日>本 | x"#)),
            ),
        ];
        for (marked, expected) in cases {
            let (left, right) = marked.split_once('^').unwrap();
            let line = format!("{left}{right}");
            let actual = target(&line, left.len(), &shell);
            assert_eq!(
                actual
                    .as_ref()
                    .map(|t| (t.role, t.prefix.as_str(), &line[t.span.clone()])),
                expected,
                "{marked}"
            );
        }
    }

    #[test]
    fn detects_path_and_command_positions() {
        let shell = Shell::new().unwrap();
        let t = target("echo x | wh", 11, &shell).unwrap();
        assert_eq!(t.role, WordRole::CommandName);
        assert_eq!(t.prefix, "wh");
        let t = target(r#"echo 'C:\Program Files\foo' tail"#, 16, &shell).unwrap();
        assert_eq!(t.role, WordRole::Argument);
        assert_eq!(t.prefix, "C:\\Program");
        assert_eq!(t.span, 5..27);
        assert_eq!(
            target("echo > out", 10, &shell).unwrap().role,
            WordRole::RedirectPath
        );
    }
}
