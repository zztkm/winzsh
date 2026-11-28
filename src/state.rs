use std::{
    collections::BTreeMap,
    env, io,
    path::{Component, Path, PathBuf, Prefix},
    process::Command,
};

use crate::syntax::{Word, explicit_path};

#[derive(Clone)]
pub struct Shell {
    pub cwd: PathBuf,
    pub env: BTreeMap<String, String>,
    pub aliases: BTreeMap<String, (String, Vec<Word>)>,
    pub exit: Option<i32>,
    pub status: i32,
}

impl Shell {
    pub fn new() -> io::Result<Self> {
        Ok(Self {
            cwd: env::current_dir()?,
            env: env::vars_os()
                .filter_map(|(k, v)| {
                    Some((k.into_string().ok()?.to_uppercase(), v.into_string().ok()?))
                })
                .collect(),
            aliases: BTreeMap::new(),
            exit: None,
            status: 0,
        })
    }

    pub fn get(&self, key: &str) -> &str {
        self.env.get(&key.to_uppercase()).map_or("", String::as_str)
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
        if !path.metadata()?.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                "not a directory",
            ));
        }
        Ok(path)
    }

    pub fn path_dirs(&self) -> impl Iterator<Item = PathBuf> + '_ {
        env::split_paths(self.get("PATH")).filter_map(|p| {
            if p.as_os_str().is_empty() {
                return None;
            }
            let dir = std::path::absolute(self.path(&p)).ok()?;
            if p.is_relative() && dir == self.cwd {
                return None;
            }
            Some(dir)
        })
    }

    pub fn extensions(&self) -> impl Iterator<Item = &str> {
        let raw = self.env.get("PATHEXT").map_or(".COM;.EXE", String::as_str);
        raw.split(';').filter(|e| {
            e.starts_with('.')
                && e.len() > 1
                && !e[1..].contains(['/', '\\', ':', '.', ' '])
                && !script_ext(&e[1..])
        })
    }

    pub fn resolve(&self, name: &str) -> Option<PathBuf> {
        if name.is_empty() {
            return None;
        }
        // Win32 may treat suffix dots and spaces as insignificant; don't
        // allow these forms to turn a script into an apparent native file.
        if name.ends_with(['.', ' ']) {
            return None;
        }
        let ext = Path::new(name).extension();
        if ext.is_some_and(|ext| script_ext(&ext.to_string_lossy())) {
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

    pub fn external(&self, path: &Path, args: &[String]) -> Command {
        let mut command = Command::new(path);
        command
            .args(args)
            .current_dir(&self.cwd)
            .env_clear()
            .envs(&self.env);
        command
    }
}

pub fn script_ext(ext: &str) -> bool {
    ["cmd", "bat", "ps1"]
        .iter()
        .any(|e| ext.eq_ignore_ascii_case(e))
}
