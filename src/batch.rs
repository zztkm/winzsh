use std::{
    io,
    os::windows::{ffi::OsStrExt, process::CommandExt},
    path::{Component, Path, Prefix},
    process::Command,
};

pub fn is_extension(ext: &str) -> bool {
    ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat")
}

fn valid_literal(value: &str) -> bool {
    // Quotes affect token boundaries, % expands even inside quotes, and line
    // breaks can truncate the command. Never feed any of them to cmd's parser.
    !value
        .chars()
        .any(|ch| matches!(ch, '"' | '%') || ch.is_control())
}

fn prefix(path: &Path) -> Option<Prefix<'_>> {
    match path.components().next() {
        Some(Component::Prefix(p)) => Some(p.kind()),
        _ => None,
    }
}

pub fn command(path: &Path, args: &[String], cwd: &Path) -> io::Result<Command> {
    // cmd.exe silently uses the Windows directory if started from a UNC cwd.
    if !matches!(prefix(cwd), Some(Prefix::Disk(_) | Prefix::VerbatimDisk(_))) {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "batch commands require a working directory with a drive letter",
        ));
    }
    let script = path
        .to_str()
        .filter(|s| {
            matches!(prefix(path), Some(Prefix::Disk(_) | Prefix::UNC(_, _))) && valid_literal(s)
        })
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "batch path cannot be passed literally to cmd.exe",
            )
        })?;

    // /S strips the outer quote pair, leaving the script name and arguments.
    // Do not use CALL (which reparses the line) or CRT-style quoting here.
    let mut line = String::from("/D /E:ON /V:OFF /S /C \"\"");
    line.push_str(script);
    line.push('"');
    for (i, arg) in args.iter().enumerate() {
        if !valid_literal(arg) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "batch argument {} cannot be passed literally to cmd.exe",
                    i + 1
                ),
            ));
        }
        line.push(' ');
        let quoted = arg.is_empty()
            || !arg
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || r"_+-./:\".contains(ch));
        if quoted {
            line.push('"');
        }
        line.push_str(arg);
        if quoted {
            line.push('"');
        }
    }
    line.push('"');

    let interpreter = crate::system::directory()?.join("cmd.exe");
    // Count the quoted executable name and separating space as well; don't
    // pass a command line that cmd.exe might truncate.
    if interpreter.as_os_str().encode_wide().count() + 3 + line.encode_utf16().count() > 8191 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "batch command line exceeds cmd.exe's length limit",
        ));
    }
    let mut command = Command::new(interpreter);
    command.raw_arg(line);
    Ok(command)
}
