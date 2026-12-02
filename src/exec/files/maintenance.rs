use std::{
    fs,
    io::{self, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    time::SystemTime,
};

use super::{Shell, flags, is_reparse, operand, report};

fn touch(path: &Path, existing_only: bool) -> io::Result<()> {
    const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x00200000;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x02000000;
    let file = match fs::OpenOptions::new()
        .access_mode(FILE_WRITE_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
    {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if existing_only {
                return Ok(());
            }
            fs::File::create_new(path)?
        }
        Err(e) => return Err(e),
    };
    if is_reparse(&file.metadata()?) {
        return Err(io::Error::other("reparse point not supported"));
    }
    let now = SystemTime::now();
    file.set_times(fs::FileTimes::new().set_accessed(now).set_modified(now))
}

fn remove(
    shell: &Shell,
    arg: &str,
    path: &Path,
    dirs_only: bool,
    recursive: bool,
) -> io::Result<()> {
    let last = arg.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next();
    if matches!(last, Some("." | "..")) || path.parent().is_none() {
        return Err(io::Error::other("refusing to remove root, . or .."));
    }
    let meta = fs::symlink_metadata(path)?;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
    if meta.file_attributes() & FILE_ATTRIBUTE_DIRECTORY == 0 {
        if dirs_only {
            return Err(io::Error::other("not a directory"));
        }
        return fs::remove_file(path);
    }
    if is_reparse(&meta) {
        // RemoveDirectoryW unlinks the directory junction/symlink itself.
        return fs::remove_dir(path);
    }
    let resolved = fs::canonicalize(path)?;
    if resolved.parent().is_none() || fs::canonicalize(&shell.cwd)?.starts_with(&resolved) {
        return Err(io::Error::other(
            "refusing to remove root, working directory or its ancestor",
        ));
    }
    if dirs_only {
        fs::remove_dir(path)
    } else if recursive {
        fs::remove_dir_all(path)
    } else {
        Err(io::Error::other("directory requires -r"))
    }
}

pub(in crate::exec) fn maintain(
    shell: &Shell,
    cmd: &str,
    args: &[String],
    err: &mut dyn Write,
) -> i32 {
    let (allowed, usage) = match cmd {
        "touch" => ("c", "usage: touch [-c] [--] PATH..."),
        "rm" => ("rRf", "usage: rm [-rf] [--] PATH..."),
        "rmdir" => ("", "usage: rmdir [--] DIR..."),
        _ => unreachable!(),
    };
    let Some((flags, paths)) = flags(args, allowed) else {
        return report(err, cmd, usage, 2);
    };
    let force = flags.contains('f');
    if paths.is_empty() && !force {
        return report(err, cmd, usage, 2);
    }
    let mut status = 0;
    for arg in paths {
        let result = operand(shell, arg).and_then(|path| {
            if cmd == "touch" {
                touch(&path, flags.contains('c'))
            } else {
                remove(
                    shell,
                    arg,
                    &path,
                    cmd == "rmdir",
                    flags.contains(['r', 'R']),
                )
            }
        });
        if let Err(e) = result
            && !(force && e.kind() == io::ErrorKind::NotFound)
        {
            status = report(err, cmd, format_args!("{arg}: {e}"), 1);
        }
    }
    status
}
