#![cfg(windows)]

use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

mod support;
#[path = "../src/system.rs"]
mod system;
use support::{Temp, probe};

struct Fixture(Temp);
impl Fixture {
    fn new() -> Self {
        let dir = Temp::new();
        fs::create_dir(dir.0.join("bin")).unwrap();
        fs::create_dir(dir.0.join("空白 日本語")).unwrap();
        fs::write(dir.0.join("bin/probe.exe"), probe()).unwrap();
        fs::write(dir.0.join("local.exe"), probe()).unwrap();
        Self(dir)
    }

    fn root(&self) -> &Path {
        &self.0.0
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_winzsh"));
        command
            .current_dir(self.root())
            .env("USERPROFILE", self.root())
            .env(
                "PATH",
                env::join_paths([self.root().join("bin"), PathBuf::from("."), PathBuf::new()])
                    .unwrap(),
            )
            .env("PATHEXT", ".BAT;.EXE");
        command
    }

    fn run(&self, script: &str) -> Output {
        self.command().args(["-c", script]).output().unwrap()
    }
}

fn text(output: &[u8]) -> &str {
    std::str::from_utf8(output).unwrap()
}

#[test]
fn quotes_and_native_windows_arguments() {
    let f = Fixture::new();
    let output = f.run(
        r#"cd "空白 日本語\" && probe argv "日本 語\" "" 'C:\Program Files\' '\\server\share'"#,
    );
    assert!(output.status.success(), "{output:?}");
    let mut lines = text(&output.stdout).lines();
    assert_eq!(
        Path::new(lines.next().unwrap()),
        f.root().join("空白 日本語")
    );
    assert_eq!(
        lines.collect::<Vec<_>>(),
        [
            r"[日本 語\]",
            "[]",
            r"[C:\Program Files\]",
            r"[\\server\share]"
        ]
    );
}

#[test]
fn windows_path_spellings_reach_the_same_file_and_directory() {
    let f = Fixture::new();
    for ((directory, filename), marker) in [
        (("plain", "data.txt"), b'a'),
        (("two words", "more data.txt"), b'b'),
        (("日本語", "資料.txt"), b'c'),
        (("it's here", "author's.txt"), b'd'),
    ] {
        let dir = f.root().join(directory);
        let relative_file = Path::new(directory).join(filename);
        fs::create_dir(&dir).unwrap();
        let bytes = [marker, 0, b'\r', b'\n', 0xff];
        fs::write(dir.join(filename), bytes).unwrap();

        let dot = Path::new(r".\");
        for (form, file_arg, dir_arg) in [
            ("relative", relative_file.clone(), PathBuf::from(directory)),
            (
                "dot-relative",
                dot.join(&relative_file),
                dot.join(directory),
            ),
            ("absolute", f.root().join(&relative_file), dir.clone()),
        ] {
            // Double quotes preserve a literal apostrophe as well as spaces.
            let read = f.run(&format!(r#"cat "{}""#, file_arg.display()));
            assert!(read.status.success(), "{form} {file_arg:?}: {read:?}");
            assert!(read.stderr.is_empty(), "{form} {file_arg:?}: {read:?}");
            assert_eq!(read.stdout, bytes, "{form} {file_arg:?}");

            let cd = f.run(&format!(r#"cd "{}" && pwd"#, dir_arg.display()));
            assert!(cd.status.success(), "{form} {dir_arg:?}: {cd:?}");
            assert!(cd.stderr.is_empty(), "{form} {dir_arg:?}: {cd:?}");
            let actual = text(&cd.stdout).strip_suffix('\n').unwrap();
            assert_eq!(Path::new(actual), dir, "{form} {dir_arg:?}");
        }
    }
}

#[test]
fn windows_path_drive_relative_and_absolute_can_read_different_files() {
    use std::path::{Component, Prefix};

    let f = Fixture::new();
    let cwd = f.root().join("cwd");
    let absolute = f.root().join("target.txt");
    let mut components = absolute.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        panic!("expected an absolute temporary path: {absolute:?}");
    };
    let drive = match prefix.kind() {
        Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => char::from(drive),
        Prefix::UNC(..) | Prefix::VerbatimUNC(..) => return, // No local drive on this fixture.
        kind => panic!("unexpected temporary path prefix: {kind:?}"),
    };
    assert_eq!(components.next(), Some(Component::RootDir));
    let suffix = components.as_path();
    let relative = cwd.join(suffix);

    // Both targets live in the fixture. Each is readable and has distinct
    // content, so treating the two spellings as equivalent fails either way.
    fs::create_dir_all(relative.parent().unwrap()).unwrap();
    fs::write(&absolute, b"drive-root-relative target").unwrap();
    fs::write(&relative, b"working-directory-relative target").unwrap();

    for (arg, expected) in [
        (
            format!("{drive}:{}", suffix.display()),
            b"working-directory-relative target".as_slice(),
        ),
        (
            format!(r"{drive}:\{}", suffix.display()),
            b"drive-root-relative target".as_slice(),
        ),
    ] {
        // Change the shell's logical cwd, not the parent process's cwd.
        let out = f.run(&format!(r#"cd cwd && cat "{arg}""#));
        assert!(out.status.success(), "{arg:?}: {out:?}");
        assert!(out.stderr.is_empty(), "{arg:?}: {out:?}");
        assert_eq!(out.stdout, expected, "{arg:?}");
    }
}

fn assert_cd_pwd_and_relative_cat(f: &Fixture, directory: &Path, bytes: &[u8]) {
    let output = f.run(&format!(
        r#"cd "{}" && pwd && cat payload.bin"#,
        directory.display()
    ));
    assert!(output.status.success(), "{directory:?}: {output:?}");
    assert!(output.stderr.is_empty(), "{directory:?}: {output:?}");
    let [reported, payload] = output
        .stdout
        .splitn(2, |&b| b == b'\n')
        .collect::<Vec<_>>()
        .try_into()
        .unwrap();
    assert_eq!(Path::new(text(reported)), directory);
    assert_eq!(payload, bytes, "{directory:?}");
}

fn configured_path_root(var: &str) -> PathBuf {
    let root = PathBuf::from(
        env::var_os(var)
            .unwrap_or_else(|| panic!("set {var} to a dedicated writable test directory")),
    );
    assert!(root.is_absolute(), "{var} must be an absolute path");
    root
}

fn path_prefix(path: &Path) -> std::path::Prefix<'_> {
    match path.components().next() {
        Some(std::path::Component::Prefix(prefix)) => prefix.kind(),
        _ => panic!("expected a Windows path prefix: {path:?}"),
    }
}

#[test]
#[ignore = "requires WINZSH_TEST_UNC_ROOT: a writable UNC test directory"]
fn windows_path_unc_supports_builtins_but_rejects_batch_cwd() {
    use std::path::Prefix;
    let root = configured_path_root("WINZSH_TEST_UNC_ROOT");
    assert!(matches!(path_prefix(&root), Prefix::UNC(..)), "{root:?}");
    let share = Temp::new_in(&root);
    let f = Fixture::new();
    fs::write(share.0.join("payload.bin"), b"UNC\0\r\n").unwrap();
    assert_cd_pwd_and_relative_cat(&f, &share.0, b"UNC\0\r\n");

    let batch = f.root().join("bin/visible.cmd");
    fs::write(&batch, b"@echo batch-ran\r\n").unwrap();
    let local = f.run(&format!(r#""{}""#, batch.display()));
    assert!(local.status.success(), "{local:?}");
    assert_eq!(text(&local.stdout).trim_end(), "batch-ran");

    let output = f.run(&format!(
        r#"cd "{}" && "{}""#,
        share.0.display(),
        batch.display()
    ));
    assert_eq!(output.status.code(), Some(126), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(
        text(&output.stderr)
            .contains("batch commands require a working directory with a drive letter"),
        "{output:?}"
    );
}

#[test]
#[ignore = "requires WINZSH_TEST_OTHER_DRIVE_ROOT on a different writable drive"]
fn windows_path_changes_drive_before_resolving_relative_paths() {
    use std::path::Prefix;
    let root = configured_path_root("WINZSH_TEST_OTHER_DRIVE_ROOT");
    let f = Fixture::new();
    let drive = |path: &Path| match path_prefix(path) {
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => letter.to_ascii_uppercase(),
        _ => panic!("expected a drive-letter path: {path:?}"),
    };
    assert_ne!(
        drive(&root),
        drive(f.root()),
        "test paths must use different drive letters"
    );

    let other = Temp::new_in(&root);
    fs::write(f.root().join("payload.bin"), b"original drive").unwrap();
    fs::write(other.0.join("payload.bin"), b"other drive\0\r\n").unwrap();
    assert_cd_pwd_and_relative_cat(&f, &other.0, b"other drive\0\r\n");
}

fn verbatim_fixture(long: bool) {
    use std::{os::windows::ffi::OsStrExt, path::Prefix};
    let f = Fixture::new();
    let root = fs::canonicalize(f.root()).unwrap();
    assert!(
        matches!(path_prefix(&root), Prefix::VerbatimDisk(_)),
        "{root:?}"
    );
    let mut directory = root.join("拡張 パス");
    if long {
        while directory.as_os_str().encode_wide().count() <= 264 {
            directory.push("long-path-component-0123456789");
        }
    } else {
        assert!(
            directory.as_os_str().encode_wide().count() < 260,
            "{directory:?}"
        );
    }
    fs::create_dir_all(&directory).unwrap();
    let payload = directory.join("payload.bin");
    fs::write(&payload, b"verbatim\0\r\n\xff").unwrap();
    assert_cd_pwd_and_relative_cat(&f, &directory, b"verbatim\0\r\n\xff");

    let direct = f.run(&format!(r#"cat "{}""#, payload.display()));
    assert!(
        direct.status.success() && direct.stderr.is_empty(),
        "{payload:?}: {direct:?}"
    );
    assert_eq!(direct.stdout, b"verbatim\0\r\n\xff");
}

#[test]
fn windows_path_verbatim_prefix_works_below_max_path() {
    verbatim_fixture(false);
}

#[test]
fn windows_path_verbatim_prefix_works_beyond_max_path() {
    verbatim_fixture(true);
}

#[test]
fn only_explicit_paths_or_path_entries_and_no_powershell_scripts() {
    let f = Fixture::new();
    fs::write(f.root().join("bin/fake.ps1"), "Write-Output should-not-run").unwrap();
    let output = f.run(r#"local 2> missing.txt || .\local.exe exit 0 && which probe; export 'PATHEXT=.PS1;.EXE'; fake 2>> missing.txt || echo rejected; .\bin\fake.ps1 2>> missing.txt || echo rejected"#);
    assert!(output.status.success(), "{output:?}");
    let out: Vec<_> = text(&output.stdout).lines().collect();
    assert_eq!(Path::new(out[0]), f.root().join("bin/probe.EXE"));
    assert_eq!(&out[1..], ["rejected", "rejected"]);
    let err = fs::read_to_string(f.root().join("missing.txt")).unwrap();
    assert!(err.contains("local: command not found"));
    assert!(err.contains("fake: command not found"));
    assert!(err.contains(r".\bin\fake.ps1: command not found"));
    assert!(output.stderr.is_empty());
    assert_eq!(f.run("probe exit 513").status.code(), Some(513));
}

#[test]
fn relative_path_entry_with_different_case_does_not_search_the_current_directory() {
    let f = Fixture::new();
    let output = f.run("cd bin && export PATH=../BIN && probe exit 23");
    assert_eq!(output.status.code(), Some(127), "{output:?}");
    assert!(text(&output.stderr).contains("probe: command not found"));

    let output = f.run(r"cd bin && export PATH=../BIN && .\probe.exe exit 23");
    assert_eq!(output.status.code(), Some(23), "{output:?}");

    fs::write(f.root().join("probe.exe"), probe()).unwrap();
    let output = f.run("cd bin && export 'PATH=../BIN;..' && which probe");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        Path::new(text(&output.stdout).trim_end()),
        f.root().join("probe.EXE")
    );
}

#[test]
fn pathext_search_uses_configured_order() {
    let f = Fixture::new();
    fs::write(f.root().join("bin/probe.COM"), probe()).unwrap();
    let output = f.run("export 'PATHEXT=.COM;.EXE'; which probe; probe exit 17");
    assert_eq!(output.status.code(), Some(17));
    assert_eq!(
        Path::new(text(&output.stdout).trim_end()),
        f.root().join("bin/probe.COM")
    );
}

#[test]
fn batch_lookup_uses_pathext_and_searches_path_before_using_later_directories() {
    let f = Fixture::new();
    fs::write(f.root().join("bin/probe.CMD"), "@exit /b 23\r\n").unwrap();
    fs::write(f.root().join("bin/job.BAT"), "@exit /b 24\r\n").unwrap();
    fs::write(f.root().join("job.CMD"), "@exit /b 25\r\n").unwrap();
    fs::write(f.root().join("local.CMD"), "@exit /b 26\r\n").unwrap();
    fs::write(f.root().join("bin/only.CMD"), "@exit /b 27\r\n").unwrap();

    let output = f.run("export 'PATHEXT=.CMD;.EXE'; which probe; probe exit 17");
    assert_eq!(output.status.code(), Some(23), "{output:?}");
    assert_eq!(
        Path::new(text(&output.stdout).trim_end()),
        f.root().join("bin/probe.CMD")
    );
    assert_eq!(
        f.run("export 'PATHEXT=.EXE;.CMD'; probe exit 17")
            .status
            .code(),
        Some(17)
    );
    assert_eq!(f.run("job").status.code(), Some(24));
    assert_eq!(f.run("export PATHEXT=.EXE; job").status.code(), Some(127));
    assert_eq!(
        f.run("export PATHEXT=.EXE; probe.cmd").status.code(),
        Some(23)
    );
    assert_eq!(f.run("local.cmd").status.code(), Some(127));
    assert_eq!(f.run(r".\local.cmd").status.code(), Some(26));

    let output = f
        .command()
        .env_remove("PATHEXT")
        .args(["-c", "which job && only"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(27), "{output:?}");
    assert_eq!(
        Path::new(text(&output.stdout).trim_end()),
        f.root().join("bin/job.BAT")
    );

    let output = f
        .command()
        .env(
            "PATH",
            env::join_paths([f.root().join("bin"), f.root().into()]).unwrap(),
        )
        .args(["-c", "export 'PATHEXT=.CMD;.BAT'; job"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(24), "{output:?}");
}

#[test]
fn batch_uses_system_cmd_and_quotes_paths_and_arguments() {
    let f = Fixture::new();
    let script = f.root().join("空白 日本語/args & (test)!.CmD");
    fs::write(&script, "@probe.exe argv %*\r\n").unwrap();
    fs::write(f.root().join("bin/cmd.exe"), probe()).unwrap();
    fs::write(f.root().join("cmd.exe"), probe()).unwrap();
    let output = f
        .command()
        .env("COMSPEC", f.root().join("cmd.exe"))
        .args([
            "-c",
            &format!(
                r#""{}" "日本 語" "" '&|<>^()!,;=' C:\plain\"#,
                script.display()
            ),
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let mut lines = text(&output.stdout).lines();
    assert_eq!(Path::new(lines.next().unwrap()), f.root());
    assert_eq!(
        lines.collect::<Vec<_>>(),
        ["[日本 語]", "[]", "[&|<>^()!,;=]", r"[C:\plain\]"]
    );

    fs::write(f.root().join("bin/backslash.cmd"), "@echo [%~1] [%~2]\r\n").unwrap();
    let output = f.run(r#"backslash.cmd "C:\Program Files\" after"#);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        text(&output.stdout).trim_end(),
        r"[C:\Program Files\] [after]"
    );
}

#[test]
fn batch_refuses_unsafe_arguments_and_paths_before_launch() {
    let f = Fixture::new();
    for name in ["check.cmd", "%TEST_NAME%.cmd"] {
        fs::write(
            f.root().join("bin").join(name),
            "@echo ran> launched.txt\r\n",
        )
        .unwrap();
    }
    for line in [
        r"check.cmd '%TEST_NAME%'",
        r#"check.cmd '" & echo wrong'"#,
        "check.cmd 'control\tcharacter'",
        "%TEST_NAME%.cmd",
    ] {
        let output = f
            .command()
            .env("TEST_NAME", "check")
            .args(["-c", &format!("{line} 2> error.txt")])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(126), "{line}: {output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        assert!(
            fs::read_to_string(f.root().join("error.txt"))
                .unwrap()
                .contains("cannot be passed literally to cmd.exe")
        );
        assert!(!f.root().join("launched.txt").exists());
    }
    let output = f.run(&format!("check.cmd {}", "x".repeat(9000)));
    assert_eq!(output.status.code(), Some(126), "{output:?}");
    assert!(text(&output.stderr).contains("cmd.exe's length limit"));
    assert!(!f.root().join("launched.txt").exists());
}

#[test]
fn batch_inherits_environment_and_cwd_and_composes_with_stdio() {
    let f = Fixture::new();
    fs::write(
        f.root().join("bin/pass.cmd"),
        "@echo off\r\nprobe.exe copy\r\nprobe.exe env MARK 1>&2\r\nexit /b 23\r\n",
    )
    .unwrap();

    let output = f.run(
        r#"export MARK="日本 語"; cd "空白 日本語"; probe emit | pass.cmd > bytes 2> error.txt"#,
    );
    assert_eq!(output.status.code(), Some(23), "{output:?}");
    assert!(
        output.stdout.is_empty() && output.stderr.is_empty(),
        "{output:?}"
    );
    let dir = f.root().join("空白 日本語");
    assert_eq!(
        fs::read_to_string(dir.join("error.txt")).unwrap(),
        "日本 語\n"
    );
    let expected: Vec<u8> = (0..=255).cycle().take(256 * 1024).collect();
    assert_eq!(fs::read(dir.join("bytes")).unwrap(), expected);

    let output = f.run(r#"cd "空白 日本語"; pass.cmd < bytes 2>> error.txt | probe copy > copied"#);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(fs::read(dir.join("copied")).unwrap(), expected);
}

#[test]
fn pipes_are_concurrent_and_binary_and_redirects_compose() {
    let f = Fixture::new();
    let output = f.run("probe emit | probe copy | probe copy > bytes && probe copy < bytes >> twice && probe copy < bytes >> twice");
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty());
    let expected: Vec<u8> = (0..=255).cycle().take(256 * 1024).collect();
    assert_eq!(fs::read(f.root().join("bytes")).unwrap(), expected);
    assert_eq!(
        fs::read(f.root().join("twice")).unwrap(),
        expected.repeat(2)
    );
    let output = f.run("echo builtin | probe copy && probe exit 7 || echo recovered");
    assert_eq!(text(&output.stdout), "builtin\nrecovered\n");
}

#[test]
fn ls_preserves_names_order_and_failures_across_operands() {
    let f = Fixture::new();
    let entries = f.root().join("entries");
    fs::create_dir(&entries).unwrap();
    fs::write(entries.join("z file"), []).unwrap();
    fs::create_dir(entries.join("a dir")).unwrap();
    fs::write(entries.join("日本語"), []).unwrap();
    let output = f.run(r#"ls entries absent "entries\z file" > result 2> errors"#);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty() && output.stderr.is_empty());
    assert_eq!(
        fs::read_to_string(f.root().join("result")).unwrap(),
        format!(
            "a dir\\\nz file\n日本語\n{}\n",
            entries.join("z file").display()
        )
    );
    assert!(
        fs::read_to_string(f.root().join("errors"))
            .unwrap()
            .contains("absent")
    );
    let output = f.run("ls entries | probe copy");
    assert!(output.status.success());
    assert_eq!(text(&output.stdout), "a dir\\\nz file\n日本語\n");
}

// Directory junctions do not require the symbolic-link privilege.
fn fixture_junction(f: &Fixture) {
    let output = Command::new("cmd.exe")
        .current_dir(f.root())
        .args(["/d", "/c", "mklink", "/J", r"bin\link", "空白 日本語"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn copies_moves_and_renames_without_external_tools() {
    let f = Fixture::new();
    let output = f.run(r#"which cp mv && cd "空白 日本語\" && mkdir -p src\empty && echo 本文 > "src\元 メモ" && cp -r src "写し 一式" && mv "写し 一式\元 メモ" -note && cp -- -note src && mv -- -note renamed && mv "写し 一式" src"#);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(text(&output.stdout), "cp: builtin\nmv: builtin\n");
    let cwd = f.root().join("空白 日本語");
    assert_eq!(
        fs::read(cwd.join("src/-note")).unwrap(),
        fs::read(cwd.join("renamed")).unwrap()
    );
    assert!(cwd.join("src/写し 一式/empty").is_dir());
    assert!(!cwd.join("-note").exists());
    assert!(
        f.run(r#"cd "空白 日本語" && mkdir many && cp src\-note renamed many"#)
            .status
            .success()
    );
    assert!(cwd.join("many/-note").is_file());
    assert!(cwd.join("many/renamed").is_file());
}

#[test]
fn transfers_do_not_clobber_aliases_merge_directories_or_recurse_into_the_source() {
    let f = Fixture::new();
    fs::write(f.root().join("a"), b"original").unwrap();
    fs::hard_link(f.root().join("a"), f.root().join("alias")).unwrap();
    fs::write(f.root().join("b"), b"keep").unwrap();
    for script in [
        "cp a a",
        "cp a alias",
        "cp a b",
        "mv a b",
        "cp bin other",
        "cp -r bin BIN",
        "mv bin bin",
        "cp a b missing",
        r"mv a missing\",
        r"cp a missing\.",
    ] {
        let output = f.run(script);
        assert_eq!(output.status.code(), Some(1), "{script}: {output:?}");
        assert!(!output.stderr.is_empty());
    }
    assert_eq!(fs::read(f.root().join("a")).unwrap(), b"original");
    assert_eq!(fs::read(f.root().join("b")).unwrap(), b"keep");
    assert!(!f.root().join("bin/bin").exists());
    assert!(!f.root().join("missing").exists());
    for script in ["cp", "mv a", "cp -x a b"] {
        assert_eq!(f.run(script).status.code(), Some(2));
    }
}

#[test]
fn recursive_copy_rejects_junctions_and_leaves_the_source_alone() {
    let f = Fixture::new();
    let link = f.root().join("bin/link");
    fixture_junction(&f);
    for script in [
        r"cp -r bin backup",
        r"cp local.exe bin\link",
        r"mv bin\link renamed",
    ] {
        assert_eq!(f.run(script).status.code(), Some(1), "{script}");
    }
    assert!(link.is_dir());
    assert!(!f.root().join("空白 日本語/local.exe").exists());
    assert!(!f.root().join("backup").exists());
}

#[test]
fn touch_updates_timestamps_without_truncating_or_creating_with_c() {
    let f = Fixture::new();
    let cwd = f.root().join("空白 日本語");
    let path = cwd.join("-ログ");
    fs::write(&path, b"keep").unwrap();
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(std::time::SystemTime::UNIX_EPOCH)
        .unwrap();
    let output = f.run(r#"which touch rm rmdir && cd "空白 日本語\" && touch -c absent && touch -- -ログ new && touch ."#);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        text(&output.stdout),
        "touch: builtin\nrm: builtin\nrmdir: builtin\n"
    );
    assert!(path.metadata().unwrap().modified().unwrap() > std::time::SystemTime::UNIX_EPOCH);
    assert_eq!(fs::read(path).unwrap(), b"keep");
    assert!(!cwd.join("absent").exists());
    assert_eq!(fs::read(cwd.join("new")).unwrap(), b"");
}

#[test]
fn removal_continues_after_errors_but_protects_directories_and_shell_cwd() {
    let f = Fixture::new();
    assert!(
        f.run(r#"mkdir -p "作業\child" && touch -- -note"#)
            .status
            .success()
    );
    for script in [
        r"rm 作業",
        r"rmdir 作業",
        r"cd 作業 && rm -r .",
        r"cd 作業\child && rm -r ..",
        r"cd 作業\child && rm -r ..\..\作業",
        r"rmdir local.exe",
        r#"rm -rf """#,
    ] {
        let output = f.run(script);
        assert_eq!(output.status.code(), Some(1), "{script}: {output:?}");
        assert!(!output.stderr.is_empty());
        assert!(f.root().join("作業/child").is_dir());
    }
    let output = f.run("rm -- missing -note");
    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).contains("missing"));
    assert!(!f.root().join("-note").exists());
    assert!(
        f.run(r"rm -f && rm -f missing && rmdir 作業\child && rm -r 作業")
            .status
            .success()
    );
    assert!(!f.root().join("作業").exists());
    for script in ["rm", "rm -x local.exe", "touch -x new", "rmdir"] {
        assert_eq!(f.run(script).status.code(), Some(2));
    }
}

#[test]
fn removing_a_junction_or_tree_never_removes_the_target_contents() {
    let f = Fixture::new();
    let sentinel = f.root().join("空白 日本語/keep");
    fs::write(&sentinel, b"keep").unwrap();
    for script in [r"rm bin\link", r"rmdir bin\link", "rm -rf bin"] {
        fixture_junction(&f);
        assert_eq!(f.run(r"touch bin\link").status.code(), Some(1));
        let output = f.run(script);
        assert!(output.status.success(), "{script}: {output:?}");
        assert!(!f.root().join("bin/link").exists());
        assert_eq!(fs::read(&sentinel).unwrap(), b"keep");
    }
}

#[test]
fn mkdir_creates_directories_relative_to_the_shell_cwd() {
    let f = Fixture::new();
    let output = f.run(r#"which mkdir && cd bin && mkdir -- "作業 用\" -logs"#);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(text(&output.stdout).trim_end(), "mkdir: builtin");
    assert!(output.stderr.is_empty());
    assert!(f.root().join("bin/作業 用").is_dir());
    assert!(f.root().join("bin/-logs").is_dir());

    let output = f.run(r"mkdir bin missing\child later");
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let err = text(&output.stderr);
    assert!(err.contains("mkdir: bin:"));
    assert!(err.contains(r"mkdir: missing\child:"));
    assert!(!f.root().join("missing").exists());
    assert!(f.root().join("later").is_dir());
}

#[test]
fn mkdir_parents_accepts_existing_directories_but_not_files_or_empty_names() {
    let f = Fixture::new();
    let output = f.run(r"mkdir -p -- -data\sub && mkdir -p -- -data\sub");
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(f.root().join("-data/sub").is_dir());

    let output = f.run(r#"mkdir -p "" local.exe local.exe\bad ok"#);
    assert_eq!(output.status.code(), Some(1));
    let err = text(&output.stderr);
    assert!(err.contains("empty directory name"));
    assert!(err.contains("mkdir: local.exe:"));
    assert!(err.contains(r"mkdir: local.exe\bad:"));
    assert!(f.root().join("ok").is_dir());
}

#[test]
fn mkdir_requires_operands_and_rejects_unknown_options() {
    let f = Fixture::new();
    for script in ["mkdir", "mkdir -p", "mkdir --", "mkdir -x unused"] {
        let output = f.run(script);
        assert_eq!(output.status.code(), Some(2), "{script}: {output:?}");
        assert!(text(&output.stderr).contains("usage: mkdir"));
    }
    assert!(!f.root().join("unused").exists());
}

#[test]
fn state_does_not_leak_from_a_pipeline() {
    let f = Fixture::new();
    let output = f.run(r#"export MARK="日本 語"; alias hello='echo "${MARK}"'; hello; cd bin | probe copy; export MARK=changed | probe copy; probe env MARK; pwd"#);
    assert!(output.status.success(), "{output:?}");
    let mut lines = text(&output.stdout).lines();
    assert_eq!(lines.next(), Some("日本 語"));
    assert_eq!(lines.next(), Some("日本 語"));
    assert_eq!(Path::new(lines.next().unwrap()), f.root());
}

#[test]
fn unalias_restores_command_lookup_and_reports_missing_names() {
    let f = Fixture::new();
    fs::write(f.root().join("remove"), "unalias missing probe -other").unwrap();
    let output = f.run("alias 'probe=echo shadow' '-other=echo dash'; unalias -a | .\\local.exe copy; probe; source remove 2> errors || which probe; probe exit 19");
    assert_eq!(output.status.code(), Some(19), "{output:?}");
    assert!(output.stderr.is_empty());
    let mut lines = text(&output.stdout).lines();
    assert_eq!(lines.next(), Some("shadow"));
    assert_eq!(
        Path::new(lines.next().unwrap()),
        f.root().join("bin/probe.EXE")
    );
    assert_eq!(lines.next(), None);
    assert_eq!(
        fs::read_to_string(f.root().join("errors")).unwrap(),
        "winzsh: unalias: missing: not defined\n"
    );

    let output =
        f.run("alias -a=echo foo=echo; unalias -- -a; alias; unalias -a; alias; which unalias");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(text(&output.stdout), "foo=echo\nunalias: builtin\n");
    for bad in ["unalias", "unalias --", "unalias -a foo", "unalias -x"] {
        assert_eq!(f.run(bad).status.code(), Some(2));
    }
    assert_eq!(f.run("unalias nope").status.code(), Some(1));
}

#[test]
fn unset_removes_names_from_shell_and_child_environment() {
    let f = Fixture::new();
    fs::write(f.root().join("remove"), "unset -- -flag MiXeD missing").unwrap();
    let output = f.run("export mixed=ok -flag=yes; unset mixed | probe copy; probe env MIXED; source remove; probe has-env MIXED; probe has-env -flag; echo 'value='$mixed; unset && which unset");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        text(&output.stdout),
        "ok\nfalse\nfalse\nvalue=\nunset: builtin\n"
    );
    assert!(output.stderr.is_empty());
    let output = f.run("export PATHEXT=; unset PATHEXT; which probe");
    assert!(output.status.success(), "{output:?}"); // absent restores default PATHEXT; empty would not
    for bad in ["unset -f NAME", "unset NAME ''", "unset NAME BAD=VALUE"] {
        let output = f.run(&format!("export NAME=kept; {bad} || probe env NAME"));
        assert_eq!(text(&output.stdout), "kept\n");
        assert_eq!(f.run(bad).status.code(), Some(2));
    }
}

#[test]
fn directory_stack_follows_source_cd_and_isolates_pipeline_changes() {
    let f = Fixture::new();
    fs::write(f.root().join("nav"), r#"pushd "空白 日本語\""#).unwrap();
    let output = f.run(r"source nav > NUL && pushd ..\bin > NUL && dirs -p; dirs -c | probe copy; pushd > NUL && probe argv test && cd .. && popd && popd > NUL && dirs");
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty());
    let bin = f.root().join("bin");
    let japanese = f.root().join("空白 日本語");
    let lines: Vec<_> = text(&output.stdout).lines().collect();
    assert_eq!(lines.len(), 7);
    assert_eq!(Path::new(lines[0]), bin);
    assert_eq!(Path::new(lines[1]), japanese);
    assert_eq!(Path::new(lines[2]), f.root());
    assert_eq!(Path::new(lines[3]), japanese);
    assert_eq!(lines[4], "[test]");
    assert_eq!(
        lines[5],
        format!("{} {}", bin.display(), f.root().display())
    );
    assert_eq!(Path::new(lines[6]), f.root());
}

#[test]
fn directory_stack_validates_operands_and_can_be_cleared() {
    let f = Fixture::new();
    fs::create_dir(f.root().join("-work")).unwrap();
    let output = f.run("pushd -- -work > NUL; pushd absent 2> errors || dirs -p; dirs -c; popd");
    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).contains("directory stack is empty"));
    let paths: Vec<_> = text(&output.stdout).lines().map(Path::new).collect();
    assert_eq!(paths, [f.root().join("-work").as_path(), f.root()]);
    assert!(
        fs::read_to_string(f.root().join("-work/errors"))
            .unwrap()
            .contains("absent")
    );
    assert_eq!(f.run("pushd").status.code(), Some(1));
    for bad in ["pushd ''", "pushd a b", "pushd -work", "popd +1", "dirs -x"] {
        assert_eq!(f.run(bad).status.code(), Some(2), "{bad}");
    }
    let output = f.run("which pushd popd dirs");
    assert_eq!(
        text(&output.stdout),
        "pushd: builtin\npopd: builtin\ndirs: builtin\n"
    );
}

#[test]
fn cd_previous_toggles_and_is_local_to_the_shell() {
    let f = Fixture::new();
    fs::write(f.root().join("enter"), r#"cd "空白 日本語\""#).unwrap();
    let output = f.run("source enter && cd - | probe copy && pwd && cd - && cd - && pwd");
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty());
    let dir = f.root().join("空白 日本語");
    let paths: Vec<_> = text(&output.stdout).lines().map(Path::new).collect();
    assert_eq!(paths, [f.root(), &dir, f.root(), &dir, &dir]);
}

#[test]
fn cd_previous_requires_a_successful_move() {
    let f = Fixture::new();
    fs::create_dir(f.root().join("-")).unwrap();
    let output = f.run("cd -");
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(text(&output.stderr).contains("cd: no previous directory"));

    let output = f.run(r"cd .\- && cd missing || cd -");
    assert!(output.status.success(), "{output:?}");
    assert!(!output.stderr.is_empty());
    assert_eq!(Path::new(text(&output.stdout).trim_end()), f.root());
    assert_eq!(f.run("cd - extra").status.code(), Some(2));
}

#[test]
fn cd_previous_tracks_stack_moves_without_consuming_stack_entries() {
    let f = Fixture::new();
    let output = f.run(r#"pushd bin > NUL && cd - && cd "空白 日本語" && pushd > NUL && cd - && cd ..\bin && popd > NUL && dirs -c && cd -"#);
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty());
    let paths: Vec<_> = text(&output.stdout).lines().map(Path::new).collect();
    assert_eq!(
        paths,
        [
            f.root(),
            &f.root().join("空白 日本語"),
            &f.root().join("bin")
        ]
    );
}

#[test]
fn tilde_and_default_cd_use_home_or_userprofile() {
    let f = Fixture::new();
    let home = f.root().join("空白 日本語");
    let output = f
        .command()
        .env("HOME", &home)
        .args([
            "-c",
            r"cd ~ && pwd && cd .. && cd && pwd && echo ok > ~\output.txt && cd -",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let paths: Vec<_> = text(&output.stdout).lines().map(Path::new).collect();
    assert_eq!(paths, [home.as_path(), home.as_path(), f.root()]);
    assert_eq!(fs::read_to_string(home.join("output.txt")).unwrap(), "ok\n");

    let output = f
        .command()
        .env_remove("HOME")
        .args(["-c", "cd ~/bin && pwd"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        Path::new(text(&output.stdout).trim_end()),
        f.root().join("bin")
    );
}

#[test]
fn functions_from_source_use_the_callers_state_and_streams() {
    let f = Fixture::new();
    fs::write(
        f.root().join("functions.wz"),
        "go() {\r\n    echo $MARK\r\n    cd \"空白 日本語\\\"\r\n}\r\nstop() { exit 19; }\r\n",
    )
    .unwrap();
    let output = f.run(
        "export MARK=definition; source functions.wz; which go; export MARK=call; go | probe copy; pwd; go > message && pwd; stop | probe copy; echo still-here",
    );
    assert!(output.status.success(), "{output:?}");
    let lines: Vec<_> = text(&output.stdout).lines().collect();
    assert_eq!(lines.len(), 5);
    assert_eq!(lines[..2], ["go: function", "call"]);
    assert_eq!(Path::new(lines[2]), f.root());
    assert_eq!(Path::new(lines[3]), f.root().join("空白 日本語"));
    assert_eq!(lines[4], "still-here");
    assert_eq!(fs::read(f.root().join("message")).unwrap(), b"call\n");
    assert_eq!(
        f.run("source functions.wz; stop; echo skipped")
            .status
            .code(),
        Some(19)
    );
}

#[test]
fn command_substitution_captures_output_without_splitting_reparsing_or_leaking_state() {
    let f = Fixture::new();
    fs::write(f.root().join("selection"), "空白 日本語\\\r\n\n").unwrap();
    let output = f.run(
        r#"export MARK=outer; probe argv "prefix $(echo "$(echo 'a ) b | $MARK ;')") " '$(echo literal)' "$(cd bin; export MARK=inner; pwd)"; probe env MARK; cd "$(cat selection | probe copy)"; pwd"#,
    );
    assert!(output.status.success(), "{output:?}");
    let lines: Vec<_> = text(&output.stdout).lines().collect();
    assert_eq!(lines.len(), 6);
    assert_eq!(Path::new(lines[0]), f.root());
    assert_eq!(
        lines[1..3],
        ["[prefix a ) b | $MARK ; ]", "[$(echo literal)]"]
    );
    assert_eq!(lines[3], format!("[{}]", f.root().join("bin").display()));
    assert_eq!(lines[4], "outer");
    assert_eq!(Path::new(lines[5]), f.root().join("空白 日本語"));
}

#[test]
fn failed_selector_does_not_execute_cd_even_if_it_prints_a_valid_path() {
    let f = Fixture::new();
    let output = f.run("pick() { cd \"$(echo '空白 日本語'; probe exit 130)\"; }\npick || pwd");
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(Path::new(text(&output.stdout).trim_end()), f.root());
    assert_eq!(f.run("echo $(probe exit 37)").status.code(), Some(37));
}

#[test]
fn failing_substitutions_do_not_open_any_enclosing_redirects() {
    let f = Fixture::new();
    let existing = f.root().join("existing");
    fs::write(&existing, b"keep this\n").unwrap();
    for cmd in [
        r#"echo "$(exit 7)" > existing 2> new-file"#,
        r#"echo skipped > existing > "$(exit 7)""#,
        r#"alias pick='echo "$(exit 7)"'; pick > existing"#,
        r#"echo input | echo "$(exit 7)" > existing"#,
    ] {
        let output = f.run(cmd);
        assert_eq!(output.status.code(), Some(7), "{cmd}: {output:?}");
        assert!(output.stdout.is_empty(), "{cmd}: {output:?}");
        assert_eq!(fs::read(&existing).unwrap(), b"keep this\n", "{cmd}");
        assert!(!f.root().join("new-file").exists(), "{cmd}");
    }
    // Successful substitutions also run before opening the outer output.
    let output = f.run(r#"echo "$(cat existing)" > existing"#);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(fs::read(existing).unwrap(), b"keep this\n");
}

#[test]
fn substitutions_in_pipeline_stages_do_not_delay_downstream_launch() {
    for (cmd, target) in [
        (
            r#"echo "$(echo called >> calls; probe await-file ready selected)" | source receive.wz"#,
            "received",
        ),
        (
            r#"echo selected > "$(echo called >> calls; probe await-file ready redirected)" | source receive.wz"#,
            "redirected",
        ),
        (
            r#"alias pick='echo "$(echo called >> calls; probe await-file ready selected)"'; export NAME=pick; $NAME | source receive.wz"#,
            "received",
        ),
    ] {
        let f = Fixture::new();
        fs::write(f.root().join("receive.wz"), "touch ready\ncat > received\n").unwrap();
        let output = f.run(cmd);
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{cmd}: {output:?}"
        );
        assert_eq!(
            fs::read(f.root().join(target)).unwrap(),
            b"selected\n",
            "{cmd}"
        );
        assert_eq!(
            fs::read(f.root().join("calls")).unwrap(),
            b"called\n",
            "{cmd}"
        );
    }
}

#[test]
fn substitution_drains_large_output_and_preserves_inner_newlines_and_trailing_spaces() {
    let f = Fixture::new();
    let large = format!("{}\r\nnext  \r\n\n", "x".repeat(128 * 1024));
    fs::write(f.root().join("large"), large.as_bytes()).unwrap();
    let output = f.run(r#"echo "$(cat large; echo diag > NUL)""#);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        output.stdout,
        format!("{}\r\nnext  \n", "x".repeat(128 * 1024)).as_bytes()
    );
    let invalid = f.run("echo $(probe emit)");
    assert_eq!(invalid.status.code(), Some(1));
    assert!(invalid.stdout.is_empty());
}

#[test]
fn malformed_definitions_do_not_execute_and_recursive_calls_are_bounded() {
    let f = Fixture::new();
    let output = f.run("bad() {\necho never\n");
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(text(&output.stderr).contains("unclosed function definition"));
    let output = f.run("loop() { loop; }\nloop");
    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).contains("evaluation nesting limit"));
    assert_eq!(f.run("bindkey 'Ctrl+]' undefined").status.code(), Some(1));
    assert_eq!(f.run("bindkey Ctrl+R undefined").status.code(), Some(2));
}

#[test]
fn source_uses_shell_cwd_and_keeps_state_and_last_status() {
    let f = Fixture::new();
    let dir = f.root().join("空白 日本語");
    fs::write(
        dir.join("設定 file"),
        "\u{feff}source inner\r\ncd ..\r\nprobe exit 7\r\n# end\r\n",
    )
    .unwrap();
    fs::write(
        dir.join("inner"),
        "export MARK=更新\nalias show='echo $MARK'",
    )
    .unwrap();
    let output = f.run(r#"cd "空白 日本語"; source "設定 file" || show; pwd"#);
    assert!(output.status.success(), "{output:?}");
    let mut lines = text(&output.stdout).lines();
    assert_eq!(lines.next(), Some("更新"));
    assert_eq!(Path::new(lines.next().unwrap()), f.root());
    assert!(output.stderr.is_empty());

    fs::write(dir.join("empty"), "# no commands\n\n").unwrap();
    assert_eq!(
        f.run(r#"cd "空白 日本語"; source "設定 file""#)
            .status
            .code(),
        Some(7)
    );
    assert!(
        f.run(r#"probe exit 3; source "空白 日本語\empty""#)
            .status
            .success()
    );
    fs::write(f.root().join("stop"), "exit\necho not-run").unwrap();
    let output = f.run("probe exit 13; source stop; echo not-run");
    assert_eq!(output.status.code(), Some(13));
    assert!(output.stdout.is_empty());
}

#[test]
fn source_inherits_streams_but_pipeline_state_is_isolated() {
    let f = Fixture::new();
    fs::write(
        f.root().join("pass"),
        "export MARK=inner\nprobe copy\nsource nested",
    )
    .unwrap();
    fs::write(
        f.root().join("nested"),
        "echo inside\nmissing\necho other > separate",
    )
    .unwrap();
    let output = f.run(
        "export MARK=outer; echo input | source pass 2> errors | probe copy > result; echo $MARK",
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(text(&output.stdout), "outer\n");
    assert!(output.stderr.is_empty());
    assert_eq!(
        fs::read_to_string(f.root().join("result")).unwrap(),
        "input\ninside\n"
    );
    assert_eq!(
        fs::read_to_string(f.root().join("separate")).unwrap(),
        "other\n"
    );
    assert!(
        fs::read_to_string(f.root().join("errors"))
            .unwrap()
            .contains("missing: command not found")
    );
}

#[test]
fn source_reports_usage_read_and_recursion_errors() {
    let f = Fixture::new();
    fs::write(f.root().join("invalid"), [0xff]).unwrap();
    fs::write(f.root().join("loop"), "source loop").unwrap();
    for (line, code, message) in [
        ("source", 2, "usage: source"),
        ("source one two", 2, "usage: source"),
        ("source absent", 1, "absent"),
        ("source invalid", 1, "invalid"),
        ("source loop", 1, "nesting limit"),
    ] {
        let output = f.run(&format!("{line} 2> err"));
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        assert!(output.stderr.is_empty());
        assert!(
            fs::read_to_string(f.root().join("err"))
                .unwrap()
                .contains(message)
        );
    }
}

#[test]
fn script_diagnostics_locate_the_failing_input_without_changing_execution() {
    let f = Fixture::new();
    let inner = f.root().join("空白 日本語").join("inner.wz");
    fs::write(&inner, "\u{feff}echo before\r\n# comment\r\necho 'bad\r\n").unwrap();
    fs::write(f.root().join("outer"), r#"source "空白 日本語\inner.wz""#).unwrap();
    let output = f.run("source outer 2> diagnostic");
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(text(&output.stdout), "before\n");
    assert!(output.stderr.is_empty());
    assert_eq!(
        fs::read_to_string(f.root().join("diagnostic")).unwrap(),
        format!("winzsh: {}:3: syntax: unclosed quote\n", inner.display())
    );

    let output = f.run("echo before\necho \"\necho after");
    assert!(output.status.success());
    assert_eq!(text(&output.stdout), "before\nafter\n");
    assert_eq!(
        text(&output.stderr),
        "winzsh: -c:2: syntax: unclosed quote\n"
    );

    let bad = f.root().join("bad.wz");
    fs::write(&bad, b"# ok\n\xff\necho not-run").unwrap();
    let output = f.command().arg(&bad).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(text(&output.stderr).starts_with(&format!("winzsh: {}:2: ", bad.display())));

    let output = f
        .command()
        .stdin(fs::File::open(bad).unwrap())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).starts_with("winzsh: <stdin>:2: "));
}

#[test]
fn self_update_cli_rejects_unknown_arguments_and_preserves_script_mode() {
    let f = Fixture::new();
    for args in [
        &["self", "unknown"][..],
        &["self", "update", "--other"],
        &["self", "update", "--check", "extra"],
    ] {
        let output = f.command().args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(text(&output.stderr).contains("winzsh self update [--check]"));
    }
    fs::write(f.root().join("self"), "echo script").unwrap();
    for args in [&["self"][..], &["--", "self"]] {
        assert_eq!(f.command().args(args).output().unwrap().stdout, b"script\n");
    }
}

#[test]
fn self_update_from_fixture_releases_replaces_a_running_exe() {
    let f = Fixture::new();
    let dir = f.root().join("空白 日本語").join("shell's [copy] & test");
    fs::create_dir(&dir).unwrap();
    let target = dir.join("renamed.exe");
    fs::write(&target, probe()).unwrap();
    let old_process = Command::new(&target)
        .arg("copy")
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let output = system::windows_powershell()
        .unwrap()
        .args(["-ExecutionPolicy", "Bypass", "-File"])
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/self-update.ps1"))
        .arg(&target)
        .arg(env!("CARGO_BIN_EXE_winzsh"))
        .arg(env!("CARGO_PKG_VERSION"))
        .output()
        .unwrap();
    assert!(old_process.wait_with_output().unwrap().status.success());
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        Command::new(&target)
            .arg("--version")
            .output()
            .unwrap()
            .stdout,
        format!("winzsh {}\n", env!("CARGO_PKG_VERSION")).as_bytes()
    );
}

#[test]
fn version_reports_the_package_version() {
    let f = Fixture::new();
    let output = f.run("which version && version > current.txt");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(text(&output.stdout), "version: builtin\n");
    assert!(output.stderr.is_empty());
    let expected = concat!("winzsh ", env!("CARGO_PKG_VERSION"), "\n");
    assert_eq!(
        fs::read_to_string(f.root().join("current.txt")).unwrap(),
        expected
    );

    let output = f.command().arg("--version").output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(text(&output.stdout), expected);
    assert!(output.stderr.is_empty());

    let output = f.run("version extra");
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(text(&output.stderr).contains("usage: version"));
}

#[test]
fn clear_is_silent_on_redirected_output() {
    let f = Fixture::new();
    let output = f.run("clear && clear > file && clear | probe copy; which clear source");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(text(&output.stdout), "clear: builtin\nsource: builtin\n");
    assert!(output.stderr.is_empty());
    assert!(fs::read(f.root().join("file")).unwrap().is_empty());
    let output = f.run("clear extra");
    assert_eq!(output.status.code(), Some(2));
    assert!(text(&output.stderr).contains("usage: clear"));
}

#[test]
fn daily_workflow_needs_no_path_entries() {
    let f = Fixture::new();
    let output = f.run(r#"unset PATH && which cat head tail && mkdir 作業 && cd 作業 && touch メモ && echo TODO: 確認 > メモ && echo 完了 >> メモ && cp メモ 控え && mv 控え 履歴 && cat 履歴 | head -n 1 && tail -n 1 履歴 && rm メモ 履歴 && cd .. && rmdir 作業"#);
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty());
    assert_eq!(
        text(&output.stdout),
        "cat: builtin\nhead: builtin\ntail: builtin\nTODO: 確認\n完了\n"
    );
    assert!(!f.root().join("作業").exists());
}

#[test]
fn filter_usage_names_the_supported_arguments() {
    for (command, usage) in [
        ("cat -z", "cat [--] [FILE...]"),
        ("head -n -1", "head [-n N] [--] [FILE]"),
        ("tail first second", "tail [-n N] [--] [FILE]"),
    ] {
        let output = Fixture::new().run(command);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(text(&output.stderr).contains(&format!("usage: {usage}")));
    }
}

#[test]
fn filters_keep_bytes_line_endings_and_unterminated_last_lines() {
    let f = Fixture::new();
    let input = b"A\xff\r\n\nb\0.c";
    fs::write(f.root().join("-data"), input).unwrap();
    fs::write(f.root().join("空白 日本語/末尾"), b"!").unwrap();
    let output = f.run(r#"cat -- -data - "空白 日本語\末尾" < "空白 日本語\末尾""#);
    assert_eq!(output.stdout, [input.as_slice(), b"!!"].concat());
    assert_eq!(f.run("head -n 2 -- -data").stdout, b"A\xff\r\n\n");
    assert_eq!(f.run("tail -n 1 -- -data").stdout, b"b\0.c");
    for cmd in ["head", "tail"] {
        assert_eq!(f.run(&format!("{cmd} -- -data")).stdout, input);
        assert!(f.run(&format!("{cmd} -n 0 -- -data")).stdout.is_empty());
        for args in [
            "-n",
            "-n -1",
            "-n 2x",
            "-n 99999999999999999999999999999",
            "one two",
        ] {
            assert_eq!(f.run(&format!("{cmd} {args}")).status.code(), Some(2));
        }
    }
}

#[test]
fn grep_is_only_resolved_as_an_external_command() {
    let f = Fixture::new();
    assert_eq!(f.run("grep").status.code(), Some(127));
    fs::write(f.root().join("bin/grep.exe"), probe()).unwrap();
    let output = f.run("which grep && grep exit 23");
    assert_eq!(output.status.code(), Some(23));
    assert_eq!(
        Path::new(text(&output.stdout).trim_end()),
        f.root().join("bin/grep.EXE")
    );
}

#[test]
fn filters_honor_stdin_ownership_and_stop_on_a_short_consumer() {
    let f = Fixture::new();
    fs::write(f.root().join("script"), "cat\necho ok\n").unwrap();
    let output = f
        .command()
        .stdin(fs::File::open(f.root().join("script")).unwrap())
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"ok\n");

    fs::write(f.root().join("data"), b"match\r\n".repeat(32768)).unwrap();
    let output = f
        .command()
        .args(["-c", "cat | head -n 1"])
        .stdin(fs::File::open(f.root().join("data")).unwrap())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"match\r\n");
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn head_leaves_shared_file_input_positioned_at_the_next_line() {
    let f = Fixture::new();
    fs::write(f.root().join("script"), "head -n 1\ncat\n").unwrap();
    fs::write(f.root().join("data"), b"one\r\ntwo\nthree").unwrap();
    let source = f.run("source script < data");
    let inherit = f
        .command()
        .arg("script")
        .stdin(fs::File::open(f.root().join("data")).unwrap())
        .output()
        .unwrap();
    for output in [source, inherit] {
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, b"one\r\ntwo\nthree");
    }
}

#[test]
fn head_leaves_shared_pipeline_input_for_builtin_and_external_consumers() {
    let f = Fixture::new();
    let first = b"one\xff\r\n";
    let rest = b"\nthird\0line\nunterminated";
    fs::write(f.root().join("data"), [first.as_slice(), rest].concat()).unwrap();
    fs::write(f.root().join("outer.wz"), "source read.wz\n").unwrap();
    for consumer in ["cat", "probe copy"] {
        fs::write(
            f.root().join("read.wz"),
            format!("head -n 0\nhead -n 1 > first\n{consumer}\n"),
        )
        .unwrap();
        let output = f.run("cat data | source outer.wz | probe copy");
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        assert_eq!(fs::read(f.root().join("first")).unwrap(), first);
        assert_eq!(output.stdout, rest, "{consumer}");
    }
}

#[test]
fn head_leaves_inherited_pipe_input_for_the_next_command() {
    let f = Fixture::new();
    for (data, first, second) in [
        (&b"one\r\ntwo\nthree"[..], &b"one\r\n"[..], &b"two\n"[..]),
        (&b"no newline\0"[..], &b"no newline\0"[..], &b""[..]),
        (&b""[..], &b""[..], &b""[..]),
    ] {
        let (read, mut write) = std::io::pipe().unwrap();
        write.write_all(data).unwrap();
        drop(write);
        let output = f
            .command()
            .args(["-c", "head -n 1 > first; head -n 1 > second; probe copy"])
            .stdin(Stdio::from(read))
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        assert_eq!(fs::read(f.root().join("first")).unwrap(), first);
        assert_eq!(fs::read(f.root().join("second")).unwrap(), second);
        assert_eq!(output.stdout, &data[first.len() + second.len()..]);
    }
}

#[test]
fn head_finishes_while_the_inherited_pipe_writer_is_still_open() {
    let f = Fixture::new();
    let (read, mut write) = std::io::pipe().unwrap();
    write.write_all(b"first\n").unwrap();
    let mut child = f
        .command()
        .args(["-c", "head -n 1 > first"])
        .stdin(Stdio::from(read))
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("head waited for EOF after receiving the requested line");
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    drop(write);
    assert!(status.success(), "{status:?}");
    assert_eq!(fs::read(f.root().join("first")).unwrap(), b"first\n");
}

#[test]
fn a_filter_rejects_appending_to_a_hard_link_of_its_input() {
    let f = Fixture::new();
    fs::write(f.root().join("data"), b"once\n").unwrap();
    fs::hard_link(f.root().join("data"), f.root().join("alias")).unwrap();
    // A bounded filter exercises the common check without risking an infinite
    // self-copy should the guard ever regress.
    for input in ["data", "< data"] {
        let output = f.run(&format!("head -n 1 {input} >> alias"));
        assert_eq!(output.status.code(), Some(1));
        assert!(text(&output.stderr).contains("also the output"));
    }
    assert_eq!(fs::read(f.root().join("data")).unwrap(), b"once\n");
}

#[test]
fn stdin_script_owns_its_input_including_inside_source() {
    let f = Fixture::new();
    fs::write(f.root().join("nested"), "probe copy > stolen").unwrap();
    fs::write(f.root().join("data"), [0, 255, 10]).unwrap();
    // More than a reader buffer: inheritance would let the child consume
    // commands which the parent's BufReader hasn't fetched yet.
    let script = format!(
        "source nested\n# {}\nprobe copy < data > result\necho piped | probe copy\necho tail\n",
        "x".repeat(128 * 1024)
    );
    let input = f.root().join("input.wz");
    fs::write(&input, script).unwrap();
    let output = f
        .command()
        .stdin(fs::File::open(input).unwrap())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(text(&output.stdout), "piped\ntail\n");
    assert!(output.stderr.is_empty());
    assert!(fs::read(f.root().join("stolen")).unwrap().is_empty());
    assert_eq!(fs::read(f.root().join("result")).unwrap(), [0, 255, 10]);
}

#[test]
fn command_and_script_file_inherit_data_on_stdin() {
    let f = Fixture::new();
    let bytes = [0, 255, 13, 10];
    let input = f.root().join("input");
    fs::write(&input, bytes).unwrap();
    fs::write(f.root().join("copy.wz"), "probe copy").unwrap();
    for args in [&["-c", "probe copy"][..], &["copy.wz"]] {
        let output = f
            .command()
            .args(args)
            .stdin(fs::File::open(&input).unwrap())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, bytes);
        assert!(output.stderr.is_empty());
    }
}

#[test]
fn scripts_and_redirected_input_do_not_load_rc_or_print_a_prompt() {
    let f = Fixture::new();
    fs::write(f.root().join(".winzshrc"), "echo wrong; exit 99\n").unwrap();
    let script = f.root().join("sample.wz");
    fs::write(&script, "\u{feff}echo script\r\nexit 7\r\necho not-run").unwrap();
    let output = f.command().arg(&script).output().unwrap();
    assert_eq!(output.status.code(), Some(7));
    assert_eq!(text(&output.stdout), "script\n");
    assert_eq!(text(&f.run("echo command").stdout), "command\n");
    let mut child = f
        .command()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"echo stdin\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(text(&output.stdout), "stdin\n");
}
