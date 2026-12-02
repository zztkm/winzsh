use std::{
    fs,
    path::{Path, PathBuf},
};

use super::replies;
use crate::{complete::Completion, state::Shell, syntax::alias_words, test_support::Temp};

#[test]
fn rejects_incomplete_or_invalid_replies_and_skips_control_characters() {
    for bad in [
        &b""[..],
        b"Sbad",
        b"Oops\0",
        b"S\xff\0",
        b"Sonly\ncontrol\0",
    ] {
        assert!(replies(bad).is_none());
    }
    let replies = replies(b"Npart=\0Sbad\x1b\0SPart=\0Npart=\0").unwrap();
    assert_eq!(replies.len(), 2);
    assert_eq!(replies[0].word, "part=");
    assert!(!replies[0].append_space);
    assert!(replies[1].append_space);
}

fn configure(shell: &mut Shell, key: &str, path: &Path) {
    shell.env.insert(key.into(), path.to_str().unwrap().into());
}

// Git for Windows is optional. Exercise the real MSYS process boundary when
// its standard installation is available (including on the Windows CI runner).
fn fixture() -> Option<(Temp, Shell, PathBuf)> {
    let mut shell = Shell::new().unwrap();
    let git = Path::new(shell.get("ProgramFiles")).join("Git");
    let bash = git.join("usr/bin/bash.exe");
    if !git.is_absolute() || !bash.is_file() {
        return None;
    }
    let tmp = Temp::new();
    shell.cwd.clone_from(&tmp.0);
    shell
        .env
        .retain(|k, _| !k.starts_with("GIT_") && !k.starts_with("WINZSH_BASH_COMPLETION_"));
    shell.env.insert("GIT_CONFIG_NOSYSTEM".into(), "1".into());
    configure(&mut shell, "WINZSH_COMPLETION_BASH", &bash);
    configure(&mut shell, "PATH", &git.join("cmd"));
    configure(&mut shell, "HOME", &tmp.0);
    configure(&mut shell, "XDG_CONFIG_HOME", &tmp.0);
    Some((tmp, shell, git))
}

fn complete(line: &str, pos: usize, shell: &Shell) -> Option<Vec<(String, usize)>> {
    Completion::new(line, pos, shell).map(|v| v.variants)
}

#[test]
fn packaged_git_script_completes_commands_options_and_live_branches() {
    let Some((tmp, mut shell, git)) = fixture() else {
        return;
    };
    configure(
        &mut shell,
        "WINZSH_BASH_COMPLETION_GIT",
        &git.join("mingw64/share/git/completion/git-completion.bash"),
    );
    shell.aliases.insert(
        "gs".into(),
        ("git switch".into(), alias_words("git switch").unwrap()),
    );
    for args in [
        &["init", "-q", "-b", "winzsh-test-main"][..],
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.org",
            "commit",
            "-qm",
            "initial",
            "--allow-empty",
        ],
    ] {
        let status = shell
            .external(&git.join("cmd/git.exe"), &[])
            .unwrap()
            .args(args)
            .status()
            .unwrap();
        assert!(status.success());
    }
    for (line, expected) in [
        ("git statu", "git status "),
        ("echo ok && Git.exe chec", "echo ok && Git.exe checkout "),
        ("git status --shor", "git status --short "),
        ("git switch winzsh-t", "git switch winzsh-test-main "),
        ("gs winzsh-t", "gs winzsh-test-main "),
        (
            "git restore --source=winzsh-t",
            "git restore --source=winzsh-test-main ",
        ),
        ("git --git-di", "git --git-dir="),
    ] {
        let variants = complete(line, line.len(), &shell).unwrap_or_default();
        assert!(
            variants.iter().any(|(s, _)| s == expected),
            "{line}: {variants:?}"
        );
    }
    fs::write(tmp.0.join("status.log"), "").unwrap();
    let line = "git statu > statu";
    assert_eq!(
        complete(line, line.len(), &shell).unwrap()[0].0,
        "git statu > status.log "
    );
}

#[test]
fn passes_literal_words_and_preserves_text_after_the_cursor() {
    let Some((tmp, mut shell, _)) = fixture() else {
        return;
    };
    let script = tmp.0.join("日本 語.bash");
    fs::write(
        &script,
        r#"
_custom() {
    [[ $COMP_CWORD == 3 && ${COMP_WORDS[1]} == 'C:\日本 語\' && ${COMP_WORDS[2]} == '' ]] || return
    [[ $1 == demo && $2 == 'a' && $3 == '' && $COMP_POINT == ${#COMP_LINE} ]] || return
    COMPREPLY=("a b" 'a$HOME' "a b")
}
complete -F _custom demo
"#,
    )
    .unwrap();
    configure(&mut shell, "WINZSH_BASH_COMPLETION_DEMO", &script);
    let line = r#"echo x | demo > out "C:\日本 語\" '' abc tail"#;
    let pos = line.find("abc").unwrap();
    let variants = complete(line, pos + 1, &shell).unwrap();
    assert_eq!(variants.len(), 2);
    for ((s, cursor), word) in variants.iter().zip(["'a b'", "'a$HOME'"]) {
        assert_eq!(s, &format!("{}{word} tail", &line[..pos]));
        assert_eq!(*cursor, pos + word.len());
    }
}

#[test]
fn falls_back_without_sourcing_any_working_directory_script() {
    let Some((tmp, mut shell, _)) = fixture() else {
        return;
    };
    fs::write(tmp.0.join("status.log"), "").unwrap();
    let script = tmp.0.join("empty.bash");
    fs::write(
        &script,
        "_empty() { COMPREPLY=(); }\ncomplete -F _empty demo\n",
    )
    .unwrap();
    configure(&mut shell, "WINZSH_BASH_COMPLETION_DEMO", &script);
    fs::write(tmp.0.join("relative.bash"), "touch unexpectedly-sourced\n").unwrap();
    configure(
        &mut shell,
        "WINZSH_BASH_COMPLETION_MISSING",
        &tmp.0.join("missing.bash"),
    );
    configure(
        &mut shell,
        "WINZSH_BASH_COMPLETION_RELATIVE",
        Path::new("relative.bash"),
    );
    for command in ["demo", "missing", "relative", "other"] {
        let line = format!("{command} statu");
        assert_eq!(
            complete(&line, line.len(), &shell).unwrap()[0].0,
            format!("{command} status.log ")
        );
    }
    assert!(!tmp.0.join("unexpectedly-sourced").exists());
}
