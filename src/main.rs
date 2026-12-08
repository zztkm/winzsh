mod batch;
mod complete;
mod console;
mod exec;
mod state;
mod syntax;
mod system;
mod update;

#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod test_support;

use std::{
    env,
    ffi::OsString,
    fs::File,
    io::{self, BufRead, BufReader},
    path::{Path, PathBuf},
};

use exec::Streams;
use state::Shell;
use syntax::input::Reader;

const VERSION_LINE: &str = concat!("winzsh ", env!("CARGO_PKG_VERSION"));

enum Mode {
    Filter {
        args: Vec<String>,
        single_use_input: bool,
    },
    Command(String),
    Script(OsString),
    Stdin {
        rc: bool,
    },
    Help,
    Version,
    SelfUpdate {
        check: bool,
    },
}

fn mode() -> Result<Mode, &'static str> {
    let mut args = env::args_os().skip(1);
    let mut rc = true;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--no-rc") => rc = false,
            Some("-h" | "--help") => return Ok(Mode::Help),
            Some("--version") => return Ok(Mode::Version),
            Some("self") => {
                let Some(subcommand) = args.next() else {
                    return Ok(Mode::Script(arg));
                };
                let usage = "usage: winzsh self update [--check]";
                if subcommand != "update" {
                    return Err(usage);
                }
                let check = match args.next() {
                    None => false,
                    Some(flag) if flag == "--check" && args.next().is_none() => true,
                    _ => return Err(usage),
                };
                return Ok(Mode::SelfUpdate { check });
            }
            Some("--builtin-filter" | "--builtin-filter-single-use-input") => {
                let single_use_input = arg == "--builtin-filter-single-use-input";
                let args = args
                    .map(|s| s.into_string().map_err(|_| "expected Unicode arguments"))
                    .collect::<Result<Vec<_>, _>>()?;
                if !args.first().is_some_and(|name| exec::is_filter(name)) {
                    return Err("expected a builtin filter name");
                }
                return Ok(Mode::Filter {
                    args,
                    single_use_input,
                });
            }
            Some("-c") => {
                let command = args
                    .next()
                    .and_then(|s| s.into_string().ok())
                    .ok_or("expected a Unicode command after -c")?;
                if args.next().is_some() {
                    return Err("unexpected argument after -c command");
                }
                return Ok(Mode::Command(command));
            }
            Some("--") => {
                let script = args.next().ok_or("expected a script after --")?;
                if args.next().is_some() {
                    return Err("script arguments are not supported");
                }
                return Ok(Mode::Script(script));
            }
            Some(s) if s.starts_with('-') => return Err("unknown option (see --help)"),
            _ => {
                if args.next().is_some() {
                    return Err("script arguments are not supported");
                }
                return Ok(Mode::Script(arg));
            }
        }
    }
    Ok(Mode::Stdin { rc })
}

fn run_reader(
    shell: &mut Shell,
    reader: impl BufRead,
    streams: &Streams,
    source: impl std::fmt::Display,
) -> io::Result<()> {
    let mut status = 0;
    let mut input = Reader::default();
    let mut number = 0;
    for (index, line) in reader.lines().enumerate() {
        number = index + 1;
        let line = line.map_err(|e| io::Error::new(e.kind(), format!("{source}:{number}: {e}")))?;
        let line = if index == 0 {
            line.trim_start_matches('\u{feff}')
        } else {
            &line
        };
        if let Some(code) = shell.run_item(
            input.push(line),
            streams,
            Some(format_args!("{source}:{number}")),
        ) {
            status = code;
        }
        if shell.exit.is_some() {
            break;
        }
    }
    if input.pending() {
        shell.run_item(
            Err("unclosed function definition"),
            streams,
            Some(format_args!("{source}:{number}")),
        );
    } else {
        shell.status = status;
    }
    Ok(())
}

fn run_file(shell: &mut Shell, path: &Path, streams: &Streams) -> io::Result<()> {
    let file = File::open(path)
        .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
    run_reader(shell, BufReader::new(file), streams, path.display())
}

fn rc_path(profile: &str) -> Option<PathBuf> {
    let profile = Path::new(profile);
    profile.is_absolute().then(|| profile.join(".winzshrc"))
}

fn load_rc(shell: &mut Shell, streams: &Streams) {
    if let Some(path) = rc_path(shell.get("USERPROFILE"))
        && let Err(e) = run_file(shell, &path, streams)
        && e.kind() != io::ErrorKind::NotFound
    {
        eprintln!("winzsh: {e}");
    }
}

fn interactive(shell: &mut Shell, rc: bool) -> io::Result<()> {
    let mut editor = console::Editor::new()?;
    let streams = Streams::interactive();
    if rc {
        load_rc(shell, &streams);
    }
    let mut input = Reader::default();
    while shell.exit.is_none() {
        match editor.read(shell, input.pending())? {
            console::Read::Line(line) => {
                shell.run_item(input.push(&line), &streams, None);
            }
            console::Read::Function(name) => shell.status = shell.call_function(&name, &streams),
            console::Read::Interrupted => {
                input.cancel();
                shell.status = 130;
            }
            console::Read::Eof => {
                if input.pending() {
                    shell.run_item(Err("unclosed function definition"), &streams, None);
                }
                break;
            }
        }
    }
    Ok(())
}

fn run() -> Result<i32, (i32, String)> {
    let mode = mode().map_err(|e| (2, e.into()))?;
    if matches!(mode, Mode::Help) {
        println!(
            "Usage: winzsh [--no-rc] [-c COMMAND | SCRIPT]\n       winzsh --version\n       winzsh self update [--check]\nCommands are read from stdin if no command or script is given."
        );
        return Ok(0);
    }
    if matches!(mode, Mode::Version) {
        println!("{VERSION_LINE}");
        return Ok(0);
    }
    if let Mode::SelfUpdate { check } = mode {
        return update::run(check).map_err(|e| (1, format!("self update: {e}")));
    }
    let mut shell = Shell::new().map_err(|e| (1, e.to_string()))?;
    let streams = Streams::default();
    match mode {
        Mode::Help | Mode::Version | Mode::SelfUpdate { .. } => unreachable!(),
        Mode::Filter {
            args,
            single_use_input,
        } => {
            return Ok(shell.builtin(&args, &Streams::for_filter(single_use_input)));
        }
        Mode::Command(command) => run_reader(&mut shell, command.as_bytes(), &streams, "-c"),
        Mode::Script(script) => run_file(&mut shell, Path::new(&script), &streams),
        Mode::Stdin { rc } if console::is_attached() => interactive(&mut shell, rc),
        Mode::Stdin { .. } => run_reader(
            &mut shell,
            io::stdin().lock(),
            &Streams::for_stdin_script(),
            "<stdin>",
        ),
    }
    .map_err(|e| (1, e.to_string()))?;
    Ok(shell.exit.unwrap_or(shell.status))
}

fn main() {
    let status = match run() {
        Ok(status) => status,
        Err((status, error)) => {
            eprintln!("winzsh: {error}");
            status
        }
    };
    std::process::exit(status);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_rc_requires_an_absolute_profile() {
        for profile in ["", ".", "..", "profile", r"C:profile", r"\profile"] {
            assert_eq!(rc_path(profile), None, "{profile}");
        }
        for profile in [r"C:\My Profile", r"\\server\share\利用者"] {
            assert_eq!(rc_path(profile), Some(Path::new(profile).join(".winzshrc")));
        }
    }
}
