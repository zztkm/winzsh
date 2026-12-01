use std::{
    fs, io,
    io::Write,
    os::windows::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
};

use super::{Shell, report};

mod maintenance;
pub(super) use maintenance::maintain;

const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

fn is_reparse(meta: &fs::Metadata) -> bool {
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

fn plain_metadata(path: &Path) -> io::Result<fs::Metadata> {
    let meta = fs::symlink_metadata(path)?;
    if is_reparse(&meta) {
        Err(io::Error::other(format!(
            "{}: reparse point not supported",
            path.display()
        )))
    } else {
        Ok(meta)
    }
}

fn operand(shell: &Shell, value: &str) -> io::Result<PathBuf> {
    if value.is_empty() {
        Err(io::Error::other("empty path"))
    } else {
        Ok(shell.path(value))
    }
}

// Parse leading short flags, including grouped flags and the end marker.
fn flags<'a>(mut args: &'a [String], allowed: &str) -> Option<(String, &'a [String])> {
    let mut found = String::new();
    while let [arg, rest @ ..] = args {
        if arg == "--" {
            return Some((found, rest));
        }
        let Some(value) = arg.strip_prefix('-').filter(|v| !v.is_empty()) else {
            break;
        };
        if !value.chars().all(|c| allowed.contains(c)) {
            return None;
        }
        found.push_str(value);
        args = rest;
    }
    Some((found, args))
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CopyFileW(src: *const u16, dst: *const u16, fail_if_exists: i32) -> i32;
    fn MoveFileExW(src: *const u16, dst: *const u16, flags: u32) -> i32;
}

fn wide_path(path: &Path) -> io::Result<Vec<u16>> {
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(io::Error::other("NUL in path"));
    }
    wide.push(0);
    Ok(wide)
}

// Both operations enforce no-overwrite in the filesystem operation itself.
// Paths passed here have a canonicalized (long-path capable) parent.
fn transfer_entry(src: &Path, dst: &Path, copy: bool) -> io::Result<()> {
    let (src, dst) = (wide_path(src)?, wide_path(dst)?);
    // SAFETY: both buffers remain live and NUL terminated for the call.
    let ok = unsafe {
        if copy {
            CopyFileW(src.as_ptr(), dst.as_ptr(), 1)
        } else {
            MoveFileExW(src.as_ptr(), dst.as_ptr(), 0)
        }
    };
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn copy_tree(src: &Path, dst: &Path) -> io::Result<()> {
    if dst.starts_with(src) {
        return Err(io::Error::other("destination is inside source"));
    }
    // Inspect before creating anything: reject junctions and never enumerate
    // our own output, even if another spelling of the destination was used.
    let mut directories = vec![PathBuf::new()];
    let mut files = Vec::new();
    let mut index = 0;
    while index < directories.len() {
        let relative = directories[index].clone();
        for entry in fs::read_dir(src.join(&relative))? {
            let entry = entry?;
            let path = relative.join(entry.file_name());
            if plain_metadata(&entry.path())?.is_dir() {
                directories.push(path);
            } else {
                files.push(path);
            }
        }
        index += 1;
    }
    for dir in directories {
        fs::create_dir(dst.join(dir))?;
    }
    for file in files {
        transfer_entry(&src.join(&file), &dst.join(&file), true)
            .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", file.display())))?;
    }
    Ok(())
}

fn transfer_one(
    shell: &Shell,
    arg: &str,
    dst: &Path,
    into_dir: bool,
    copy: bool,
    recursive: bool,
) -> io::Result<()> {
    let path = operand(shell, arg)?;
    let meta = plain_metadata(&path)?;
    let src = fs::canonicalize(path)?;
    let target = if into_dir {
        dst.join(
            src.file_name()
                .ok_or_else(|| io::Error::other("no source file name"))?,
        )
    } else {
        dst.to_owned()
    };
    let name = target
        .file_name()
        .ok_or_else(|| io::Error::other("no destination file name"))?;
    let parent = target
        .parent()
        .ok_or_else(|| io::Error::other("no destination parent"))?;
    let target = fs::canonicalize(parent)?.join(name);
    if copy && meta.is_dir() {
        if !recursive {
            return Err(io::Error::other("directory requires -r"));
        }
        copy_tree(&src, &target)
    } else {
        if !copy && meta.is_dir() && fs::canonicalize(&shell.cwd)?.starts_with(&src) {
            return Err(io::Error::other(
                "cannot move working directory or its ancestor",
            ));
        }
        transfer_entry(&src, &target, copy)
    }
}

pub(super) fn transfer(shell: &Shell, cmd: &str, args: &[String], err: &mut dyn Write) -> i32 {
    let copy = cmd == "cp";
    let usage = if copy {
        "usage: cp [-r|-R] [--] SRC... DEST"
    } else {
        "usage: mv [--] SRC... DEST"
    };
    let Some((flags, [sources @ .., dest])) = flags(args, if copy { "rR" } else { "" }) else {
        return report(err, cmd, usage, 2);
    };
    if sources.is_empty() {
        return report(err, cmd, usage, 2);
    }
    let dest_info = operand(shell, dest).and_then(|dst| {
        let dir = match plain_metadata(&dst) {
            Ok(meta) => meta.is_dir(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(e) => return Err(e),
        };
        if !dir && (dest.ends_with(['/', '\\']) || dest.ends_with("/.") || dest.ends_with("\\.")) {
            return Err(io::Error::other(
                "expected an existing destination directory",
            ));
        }
        Ok((dst, dir))
    });
    let (dst, dir) = match dest_info {
        Ok(pair) => pair,
        Err(e) => return report(err, cmd, format_args!("{dest}: {e}"), 1),
    };
    if sources.len() > 1 && !dir {
        return report(
            err,
            cmd,
            "multiple sources require a destination directory",
            1,
        );
    }
    let mut status = 0;
    for arg in sources {
        if let Err(e) = transfer_one(shell, arg, &dst, dir, copy, !flags.is_empty()) {
            status = report(err, cmd, format_args!("{arg} -> {dest}: {e}"), 1);
        }
    }
    status
}
