use std::{
    cell::OnceCell,
    collections::BTreeMap,
    env, fs, io,
    os::windows::ffi::OsStrExt,
    path::{Component, Path, PathBuf, Prefix},
    process::Command,
    sync::Arc,
};

use crate::{
    batch,
    syntax::{Program, Word, explicit_path},
};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CompareStringOrdinal(
        left: *const u16,
        left_len: i32,
        right: *const u16,
        right_len: i32,
        ignore_case: i32,
    ) -> i32;
}

fn strip_home_prefix<'a>(cwd: &'a Path, home: &Path) -> Option<&'a Path> {
    let mut remaining = cwd.components();
    for expected in home.components() {
        let actual = remaining.next()?;
        if actual == expected {
            continue;
        }
        if !matches!(
            (actual, expected),
            (Component::Prefix(_), Component::Prefix(_))
                | (Component::Normal(_), Component::Normal(_))
        ) {
            return None;
        }
        let left: Vec<_> = actual.as_os_str().encode_wide().collect();
        let right: Vec<_> = expected.as_os_str().encode_wide().collect();
        let left_len = i32::try_from(left.len()).ok()?;
        let right_len = i32::try_from(right.len()).ok()?;
        const CSTR_EQUAL: i32 = 2;
        // Both UTF-16 buffers are valid for their explicit lengths for this call.
        if unsafe { CompareStringOrdinal(left.as_ptr(), left_len, right.as_ptr(), right_len, 1) }
            != CSTR_EQUAL
        {
            return None;
        }
    }
    Some(remaining.as_path())
}

#[derive(Clone)]
pub struct Shell {
    pub cwd: PathBuf,
    pub previous_dir: Option<PathBuf>,
    // Only saved entries; cwd is always the live top, even after ordinary cd.
    pub saved_dirs: Vec<PathBuf>,
    pub env: BTreeMap<String, String>,
    pub aliases: BTreeMap<String, (String, Vec<Word>)>,
    pub functions: BTreeMap<String, Arc<Program>>,
    pub bindings: BTreeMap<u16, String>,
    pub source_depth: usize,
    pub evaluation_depth: usize,
    pub exit: Option<i32>,
    pub status: i32,
}

impl Shell {
    pub fn new() -> io::Result<Self> {
        Ok(Self {
            cwd: env::current_dir()?,
            previous_dir: None,
            saved_dirs: Vec::new(),
            env: env::vars_os()
                .filter_map(|(k, v)| {
                    Some((k.into_string().ok()?.to_uppercase(), v.into_string().ok()?))
                })
                .collect(),
            aliases: BTreeMap::new(),
            functions: BTreeMap::new(),
            bindings: BTreeMap::new(),
            source_depth: 0,
            evaluation_depth: 0,
            exit: None,
            status: 0,
        })
    }

    pub fn get(&self, key: &str) -> &str {
        self.env.get(&key.to_uppercase()).map_or("", String::as_str)
    }

    pub fn home(&self) -> &str {
        let home = self.get("HOME");
        if home.is_empty() {
            self.get("USERPROFILE")
        } else {
            home
        }
    }

    pub fn expand(&self, word: &Word) -> Option<String> {
        word.expand(self.home(), |key| self.get(key).to_owned())
    }

    pub fn prompt_directory(&self) -> String {
        let home = Path::new(self.home());
        if home.is_absolute()
            && let Some(relative) = strip_home_prefix(&self.cwd, home)
        {
            if relative.as_os_str().is_empty() {
                return "~".into();
            }
            return format!("~\\{}", relative.display());
        }
        self.cwd.display().to_string()
    }

    pub fn path(&self, path: impl AsRef<Path>) -> PathBuf {
        let path = path.as_ref();
        let mut components = path.components();
        let disk = match components.next() {
            Some(Component::Prefix(prefix)) => match prefix.kind() {
                Prefix::Disk(drive) => Some(drive),
                _ => None,
            },
            _ => None,
        };
        if let (false, Some(drive)) = (path.has_root(), disk) {
            if matches!(self.cwd.components().next(), Some(Component::Prefix(p))
                if matches!(p.kind(), Prefix::Disk(d) | Prefix::VerbatimDisk(d) if d == drive))
            {
                return self.cwd.join(components.as_path());
            }
            return std::path::absolute(path).unwrap_or_else(|_| path.into());
        }
        self.cwd.join(path)
    }

    pub fn directory(&self, path: &str) -> io::Result<PathBuf> {
        let path = std::path::absolute(self.path(path))?;
        ensure_directory(&path)?;
        Ok(path)
    }

    pub fn path_dirs(&self) -> impl Iterator<Item = PathBuf> + '_ {
        let canonical_cwd = OnceCell::new();
        env::split_paths(self.get("PATH")).filter_map(move |p| {
            if p.as_os_str().is_empty() {
                return None;
            }
            let dir = std::path::absolute(self.path(&p)).ok()?;
            if p.is_relative() {
                if dir == self.cwd {
                    return None;
                }
                // Compare resolved paths: a differently spelled relative entry
                // may still point to the working directory.
                if let Some(cwd) = canonical_cwd
                    .get_or_init(|| fs::canonicalize(&self.cwd).ok())
                    .as_ref()
                    && fs::canonicalize(&dir).is_ok_and(|resolved| resolved == *cwd)
                {
                    return None;
                }
            }
            Some(dir)
        })
    }

    pub fn extensions(&self) -> impl Iterator<Item = &str> {
        let raw = self
            .env
            .get("PATHEXT")
            .map_or(".COM;.EXE;.BAT;.CMD", String::as_str);
        raw.split(';').filter(|e| {
            e.starts_with('.')
                && e.len() > 1
                && !e[1..].contains(['/', '\\', ':', '.', ' '])
                && !requires_explicit_interpreter(&e[1..])
        })
    }

    pub fn resolve(&self, name: &str) -> Option<PathBuf> {
        if name.is_empty() {
            return None;
        }
        // Win32 may treat suffix dots and spaces as insignificant; don't
        // let these forms bypass checking the actual extension.
        if name.ends_with(['.', ' ']) {
            return None;
        }
        let ext = Path::new(name).extension();
        if ext.is_some_and(|ext| requires_explicit_interpreter(&ext.to_string_lossy())) {
            return None;
        }
        let paths: Box<dyn Iterator<Item = PathBuf>> = if explicit_path(name) {
            Box::new(std::iter::once(std::path::absolute(self.path(name)).ok()?))
        } else {
            Box::new(self.path_dirs().map(|d| d.join(name)))
        };
        for path in paths {
            if ext.is_some() {
                if path.is_file() {
                    return Some(path);
                }
            } else {
                for ext in self.extensions() {
                    let mut candidate = path.as_os_str().to_owned();
                    candidate.push(ext);
                    let candidate = PathBuf::from(candidate);
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
        None
    }

    pub fn resolve_prompt_exe(&self, name: &str) -> Option<PathBuf> {
        let path = Path::new(name);
        if !path.extension()?.eq_ignore_ascii_case("exe") {
            return None;
        }
        if explicit_path(name) {
            return (path.is_absolute() && path.is_file()).then(|| path.to_owned());
        }
        // This lookup runs automatically after cd. Never resolve a relative PATH
        // entry against the new working directory.
        env::split_paths(self.get("PATH"))
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join(path))
            .find(|exe| exe.is_file())
    }

    pub fn external(&self, path: &Path, args: &[String]) -> io::Result<Command> {
        let mut command = if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(batch::is_extension)
        {
            batch::command(path, args, &self.cwd)?
        } else {
            let mut command = Command::new(path);
            command.args(args);
            command
        };
        command.current_dir(&self.cwd).env_clear().envs(&self.env);
        Ok(command)
    }
}

pub fn ensure_directory(path: &Path) -> io::Result<()> {
    if path.metadata()?.is_dir() {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            "not a directory",
        ))
    }
}

pub fn requires_explicit_interpreter(ext: &str) -> bool {
    ext.eq_ignore_ascii_case("ps1")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_exe_lookup_is_independent_of_the_working_directory() {
        let exe = env::current_exe().unwrap();
        let name = exe.file_name().unwrap().to_str().unwrap();
        let bin = exe.parent().unwrap();
        let mut shell = Shell::new().unwrap();
        shell.cwd = bin.parent().unwrap().to_owned();
        shell.env.insert(
            "PATH".into(),
            bin.file_name().unwrap().to_str().unwrap().into(),
        );
        assert_eq!(shell.resolve_prompt_exe(name), None);
        assert_eq!(
            shell.resolve_prompt_exe(exe.to_str().unwrap()),
            Some(exe.clone())
        );

        shell.cwd = bin.to_owned();
        shell.env.insert("PATH".into(), ";.".into());
        assert_eq!(shell.resolve_prompt_exe(name), None);
        assert_eq!(shell.resolve_prompt_exe(&format!(r".\{name}")), None);
        shell
            .env
            .insert("PATH".into(), bin.to_str().unwrap().into());
        assert_eq!(shell.resolve_prompt_exe(name), Some(exe));
    }

    #[test]
    fn prompt_directory_abbreviates_only_the_home_directory_and_its_descendants() {
        let mut shell = Shell::new().unwrap();
        shell.env.insert("HOME".into(), r"C:\Users\me".into());
        shell.cwd = PathBuf::from(r"C:\Users\me");
        assert_eq!(shell.prompt_directory(), "~");
        shell.cwd.push("dev");
        assert_eq!(shell.prompt_directory(), r"~\dev");
        shell.cwd = PathBuf::from(r"C:\Users\me-other");
        assert_eq!(shell.prompt_directory(), r"C:\Users\me-other");
    }

    #[test]
    fn prompt_directory_matches_home_ignoring_case_but_preserves_the_suffix() {
        let mut shell = Shell::new().unwrap();
        shell.env.insert("HOME".into(), r"C:\Users\mölle".into());
        for (cwd, expected) in [
            (r"c:\USERS\MÖLLE", "~"),
            (r"c:\USERS\MÖLLE\Dev", r"~\Dev"),
            (r"C:\Users\MÖLLE-other", r"C:\Users\MÖLLE-other"),
            (r"D:\Users\MÖLLE", r"D:\Users\MÖLLE"),
        ] {
            shell.cwd = PathBuf::from(cwd);
            assert_eq!(shell.prompt_directory(), expected);
        }
    }

    #[test]
    fn prompt_directory_matches_unc_home_ignoring_case() {
        let mut shell = Shell::new().unwrap();
        shell
            .env
            .insert("HOME".into(), r"\\server\share\home".into());
        shell.cwd = PathBuf::from(r"\\SERVER\SHARE\HOME\Dev");
        assert_eq!(shell.prompt_directory(), r"~\Dev");
    }
}
