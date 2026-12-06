use std::{
    collections::{BTreeMap, HashSet},
    fs,
    os::windows::fs::MetadataExt,
    path::Path,
};

use crate::{
    batch,
    exec::BUILTINS,
    state::{Shell, requires_explicit_interpreter},
    syntax::{alias_words, explicit_path},
};

struct Target {
    start: usize,
    end: usize,
    command: bool,
    prefix: String,
}

fn target(line: &str, cursor: usize, shell: &Shell) -> Option<Target> {
    let left = &line[..cursor];
    let mut start = cursor;
    let mut word = false;
    let mut quote = None;
    let mut command = true;
    let mut redirect = false;
    let mut chars = left.char_indices().peekable();
    while let Some((i, ch)) = chars.next() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            continue;
        }
        if ch.is_whitespace() || matches!(ch, ';' | '|' | '&' | '<' | '>') {
            if word {
                if redirect {
                    redirect = false;
                } else {
                    command = false;
                }
            }
            word = false;
            match ch {
                ';' | '|' | '&' => {
                    command = true;
                    redirect = false;
                }
                '<' | '>' => redirect = true,
                _ => {}
            }
            continue;
        }
        if !word {
            if ch == '#' {
                return None;
            }
            // As in the parser, 2 is part of 2>/2>> only at a token boundary.
            // Let the next iteration handle > as a redirection operator.
            if ch == '2' && chars.peek().is_some_and(|&(_, next)| next == '>') {
                continue;
            }
            start = i;
            word = true;
        }
        if matches!(ch, '\'' | '"') {
            quote = Some(ch);
        }
    }
    if !word {
        start = cursor;
    }
    let mut raw = left[start..].to_owned();
    if let Some(q) = quote {
        raw.push(q);
    }
    let prefix = if raw.is_empty() {
        String::new()
    } else {
        if raw == "~" && !shell.home().is_empty() {
            raw.push('\\');
        }
        let words = alias_words(&raw).ok()?;
        shell.expand(words.first()?)
    };
    let mut end = line.len();
    for (i, ch) in line[cursor..].char_indices() {
        match (quote, ch) {
            (Some(q), ch) if ch == q => quote = None,
            (None, '\'' | '"') => quote = Some(ch),
            (None, ch) if ch.is_whitespace() || matches!(ch, ';' | '|' | '&' | '<' | '>') => {
                end = cursor + i;
                break;
            }
            _ => {}
        }
    }
    Some(Target {
        start,
        end,
        command: command && !redirect,
        prefix,
    })
}

fn quote_word(word: &str) -> String {
    // Adjacent quoted pieces form one word; a double-quoted apostrophe is literal.
    if word.starts_with('~')
        || word.chars().any(|ch| {
            ch.is_whitespace() || matches!(ch, '$' | '#' | '\'' | '"' | '<' | '>' | '|' | '&' | ';')
        })
    {
        format!("'{}'", word.replace('\'', "'\"'\"'"))
    } else {
        word.into()
    }
}

fn add(candidates: &mut BTreeMap<String, (String, bool)>, name: String, directory: bool) {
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

fn history_variants(
    line: &str,
    history: &[String],
    words: &[(String, usize)],
) -> Vec<(String, usize)> {
    let mut seen: HashSet<&str> = words.iter().map(|(word, _)| word.as_str()).collect();
    history
        .iter()
        .rev()
        .filter(|entry| entry.len() > line.len() && entry.starts_with(line))
        .filter(|entry| seen.insert(entry.as_str()))
        .map(|entry| (entry.clone(), entry.len()))
        .collect()
}

pub struct Completion {
    variants: Vec<(String, usize)>,
    next: usize,
    cycle: bool,
}

impl Completion {
    pub fn new(line: &str, cursor: usize, shell: &Shell, history: &[String]) -> Option<Self> {
        let mut variants = Self::word_variants(line, cursor, shell);
        let only_history = variants.is_empty();
        if cursor == line.len() && !history.is_empty() && !line.trim().is_empty() {
            variants.extend(history_variants(line, history, &variants));
        }
        if variants.is_empty() {
            return None;
        }
        // A lone word completion can continue into a directory or the next word.
        // A recalled line is complete: another Tab should leave it intact.
        let cycle = only_history || variants.len() > 1;
        Some(Self {
            variants,
            next: 0,
            cycle,
        })
    }

    fn word_variants(line: &str, cursor: usize, shell: &Shell) -> Vec<(String, usize)> {
        let Some(target) = target(line, cursor, shell) else {
            return Vec::new();
        };
        let prefix = &target.prefix;
        let mut candidates = BTreeMap::new();
        let bare_command = target.command && !explicit_path(prefix);
        if bare_command {
            let folded = prefix.to_uppercase();
            for name in BUILTINS
                .iter()
                .copied()
                .chain(shell.aliases.keys().map(String::as_str))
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
                if !is_dir && target.command && (bare_command || !command_ext(shell, &name)) {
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
        let suffix = &line[target.end..];
        candidates
            .into_values()
            .map(|(name, is_dir)| {
                let mut new = format!("{}{}", &line[..target.start], quote_word(&name));
                if !is_dir && (suffix.is_empty() || suffix.starts_with(['|', '&', ';', '<', '>'])) {
                    new.push(' ');
                }
                let cursor = new.len();
                new.push_str(suffix);
                (new, cursor)
            })
            .collect()
    }

    pub fn advance(&mut self, line: &mut String, cursor: &mut usize) -> bool {
        let (value, pos) = &self.variants[self.next];
        line.clone_from(value);
        *cursor = *pos;
        self.next = (self.next + 1) % self.variants.len();
        self.cycle
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        Completion::new(line, line.len(), shell, &[])
            .into_iter()
            .flat_map(|completion| completion.variants.into_iter().map(|(s, _)| s))
            .collect()
    }

    #[test]
    fn every_builtin_is_offered_without_external_tools() {
        let mut shell = Shell::new().unwrap();
        shell.env.insert("PATH".into(), String::new());
        let all = Completion::new("", 0, &shell, &[]).unwrap();
        for name in BUILTINS {
            assert!(
                all.variants
                    .iter()
                    .any(|(word, _)| word == &format!("{name} ")),
                "{name}"
            );
        }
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
            assert!(
                !target(&format!("{prefix}ech"), prefix.len() + 3, &shell)
                    .unwrap()
                    .command
            );
        }
    }

    #[test]
    fn cycles_word_then_distinct_history_lines_newest_first() {
        let mut shell = Shell::new().unwrap();
        shell.env.insert("PATH".into(), String::new());
        shell.cwd = std::env::current_exe().unwrap(); // no filesystem candidates
        let history = [
            "echo latest",
            "echo older",
            "echo middle",
            "echo ",
            "ech",
            "Echo other",
            "echo latest",
        ]
        .map(String::from);
        let mut line = String::from("ech");
        let mut cursor = line.len();
        let mut completion = Completion::new(&line, cursor, &shell, &history).unwrap();
        for expected in ["echo ", "echo latest", "echo middle", "echo older", "echo "] {
            assert!(completion.advance(&mut line, &mut cursor));
            assert_eq!(line, expected);
            assert_eq!(cursor, line.len());
        }
    }

    #[test]
    fn recalls_verbatim_text_even_without_a_word_target() {
        let shell = Shell::new().unwrap();
        let history = [String::from(r#"echo "日 本\"  # 作業\"#)];
        let mut line = String::from(r#"echo "日 本\"  # 作"#);
        let mut cursor = line.len();
        let mut completion = Completion::new(&line, cursor, &shell, &history).unwrap();
        for _ in 0..2 {
            assert!(completion.advance(&mut line, &mut cursor));
            assert_eq!(line, history[0]);
            assert_eq!(cursor, line.len());
        }
    }

    #[test]
    fn empty_blank_and_midline_inputs_only_offer_word_completions() {
        let mut shell = Shell::new().unwrap();
        shell.env.insert("PATH".into(), String::new());
        let history = ["  echo blank", "ech tail plus"].map(String::from);
        for (line, cursor) in [("", 0), ("  ", 2), ("ech tail", 3)] {
            let variants = |history: &[String]| {
                Completion::new(line, cursor, &shell, history)
                    .unwrap()
                    .variants
            };
            assert_eq!(variants(&history), variants(&[]));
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
            let mut completion = Completion::new(line, cursor, &shell, &[]).unwrap();
            let (mut result, mut cursor) = (String::new(), cursor);
            assert!(!completion.advance(&mut result, &mut cursor));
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
            let quoted = quote_word(&value);
            let words = alias_words(&quoted).unwrap();
            proptest::prop_assert_eq!(words.len(), 1);
            proptest::prop_assert_eq!(
                words[0].expand(r"C:\Unexpected home", |_| panic!("literal must not expand")),
                value
            );
        }
    }

    #[test]
    fn escapes_completion_as_one_literal_word() {
        let value = r#".\日本 語\a'$NAME&b\"#;
        let quoted = quote_word(value);
        assert_eq!(
            alias_words(&quoted).unwrap()[0].expand("", |_| panic!()),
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
    fn detects_path_and_command_positions() {
        let shell = Shell::new().unwrap();
        let t = target("echo x | wh", 11, &shell).unwrap();
        assert!(t.command);
        assert_eq!(t.prefix, "wh");
        let t = target(r#"echo 'C:\Program Files\foo' tail"#, 16, &shell).unwrap();
        assert!(!t.command);
        assert_eq!(t.prefix, "C:\\Program");
        assert_eq!(t.end, 27);
        assert!(!target("echo > out", 10, &shell).unwrap().command);
    }
}
