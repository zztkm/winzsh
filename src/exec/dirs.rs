use std::{
    io::{self, Write},
    mem,
};

use super::report;
use crate::state::{Shell, ensure_directory};

impl Shell {
    pub(super) fn directory_stack(
        &mut self,
        name: &str,
        args: &[String],
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> io::Result<i32> {
        let mut separator = " ";
        match (name, args) {
            ("pushd" | "popd", []) => {
                let Some(saved) = self.saved_dirs.last_mut() else {
                    return Ok(report(err, name, "directory stack is empty", 1));
                };
                // cd, removal or rename since the push must not lose the entry
                // if we can't return to it. Keep paths in their native spelling.
                if let Err(e) = ensure_directory(saved) {
                    return Ok(report(
                        err,
                        name,
                        format_args!("{}: {e}", saved.display()),
                        1,
                    ));
                }
                mem::swap(&mut self.cwd, saved);
                if name == "popd" {
                    self.saved_dirs.pop();
                }
            }
            ("pushd", args) => {
                let path = match args {
                    [path] if !path.is_empty() && !path.starts_with(['-', '+']) => path,
                    [end, path] if end == "--" && !path.is_empty() => path,
                    _ => return Ok(report(err, name, "usage: pushd [[--] DIR]", 2)),
                };
                let next = match self.directory(path) {
                    Ok(dir) => dir,
                    Err(e) => return Ok(report(err, name, format_args!("{path}: {e}"), 1)),
                };
                self.saved_dirs.push(mem::replace(&mut self.cwd, next));
            }
            ("dirs", []) => {}
            ("dirs", [arg]) if arg == "-p" => separator = "\n",
            ("dirs", [arg]) if arg == "-c" => {
                self.saved_dirs.clear();
                return Ok(0);
            }
            ("dirs", _) => return Ok(report(err, name, "usage: dirs [-p|-c]", 2)),
            ("popd", _) => return Ok(report(err, name, "usage: popd", 2)),
            _ => unreachable!(),
        }
        write!(out, "{}", self.cwd.display())?;
        for saved in self.saved_dirs.iter().rev() {
            write!(out, "{separator}{}", saved.display())?;
        }
        writeln!(out)?;
        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::Temp;

    #[test]
    fn failed_return_to_a_removed_directory_keeps_the_stack() {
        let dir = Temp::new();
        let mut shell = Shell::new().unwrap();
        shell.cwd.clone_from(&dir.0);
        let saved = dir.0.join("gone");
        std::fs::create_dir(&saved).unwrap();
        shell.saved_dirs.push(saved.clone());
        std::fs::remove_dir(&saved).unwrap();
        for name in ["popd", "pushd"] {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            assert_eq!(
                shell
                    .directory_stack(name, &[], &mut out, &mut err)
                    .unwrap(),
                1
            );
            assert!(out.is_empty());
            assert!(String::from_utf8(err).unwrap().contains("gone"));
            assert_eq!(shell.cwd, dir.0);
            assert_eq!(shell.saved_dirs.as_slice(), std::slice::from_ref(&saved));
        }
    }
}
