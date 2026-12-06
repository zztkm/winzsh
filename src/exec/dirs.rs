use std::{
    io::{self, Write},
    mem,
    path::PathBuf,
};

use super::report;
use crate::state::{Shell, ensure_directory};

impl Shell {
    fn change_directory(&mut self, next: PathBuf) {
        self.previous_dir = Some(mem::replace(&mut self.cwd, next));
    }

    pub(super) fn cd(
        &mut self,
        args: &[String],
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> io::Result<i32> {
        let (next, print) = match args {
            [] if !self.home().is_empty() => (self.directory(self.home())?, false),
            [arg] if arg == "-" => {
                let Some(previous) = &self.previous_dir else {
                    return Ok(report(err, "cd", "no previous directory", 1));
                };
                ensure_directory(previous)?;
                (previous.clone(), true)
            }
            [path] if !path.is_empty() => (self.directory(path)?, false),
            _ => return Ok(report(err, "cd", "usage: cd [directory|-]", 2)),
        };
        self.change_directory(next);
        if print {
            writeln!(out, "{}", self.cwd.display())?;
        }
        Ok(0)
    }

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
                let next = mem::replace(saved, self.cwd.clone());
                self.change_directory(next);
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
                self.saved_dirs.push(self.cwd.clone());
                self.change_directory(next);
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

    proptest::proptest! {
        #[test]
        fn directory_commands_match_a_live_front_stack_model(
            ops in proptest::collection::vec((0u8..8, 0usize..3), 1..100),
        ) {
            let dir = Temp::new();
            let paths = [dir.0.join("a"), dir.0.join("b"), dir.0.join("missing")];
            for path in &paths[..2] {
                std::fs::create_dir(path).unwrap();
            }
            let mut shell = Shell::new().unwrap();
            shell.cwd.clone_from(&paths[0]);
            shell.env.remove("HOME");
            shell.env.remove("USERPROFILE");
            let mut stack = vec![0];
            let mut previous = None;

            for (op, path) in ops {
                let old = stack[0];
                let mut out = Vec::new();
                let mut err = Vec::new();
                let operand = paths[path].to_str().unwrap().to_owned();
                let status = match op {
                    0 => shell.cd(&[operand], &mut out, &mut err).unwrap_or(1),
                    1 => shell.cd(&["-".into()], &mut out, &mut err).unwrap(),
                    2 => shell.directory_stack("pushd", &[operand], &mut out, &mut err).unwrap(),
                    3 => shell.directory_stack("pushd", &[], &mut out, &mut err).unwrap(),
                    4 => shell.directory_stack("popd", &[], &mut out, &mut err).unwrap(),
                    5 => shell.directory_stack("dirs", &["-c".into()], &mut out, &mut err).unwrap(),
                    6 => shell.cd(&[], &mut out, &mut err).unwrap(),
                    _ => shell.cd(&[String::new()], &mut out, &mut err).unwrap(),
                };

                let (expected, moved) = match op {
                    0 if path < 2 => { stack[0] = path; (0, true) }
                    1 if previous.is_some() => { stack[0] = previous.unwrap(); (0, true) }
                    2 if path < 2 => { stack.insert(0, path); (0, true) }
                    3 if stack.len() > 1 => { stack.swap(0, 1); (0, true) }
                    4 if stack.len() > 1 => { stack.remove(0); (0, true) }
                    5 => { stack.truncate(1); (0, false) }
                    6 | 7 => (2, false),
                    _ => (1, false),
                };
                if moved {
                    previous = Some(old);
                }
                proptest::prop_assert_eq!(status, expected, "operation {}", op);
                proptest::prop_assert_eq!(&shell.cwd, &paths[stack[0]]);
                proptest::prop_assert_eq!(shell.previous_dir.as_ref(), previous.map(|i| &paths[i]));
                proptest::prop_assert!(
                    shell.saved_dirs.iter().rev().eq(stack[1..].iter().map(|&i| &paths[i]))
                );
                let expected_out = match (status, op) {
                    (0, 1) => format!("{}\n", paths[stack[0]].display()),
                    (0, 2..=4) => stack.iter().map(|&i| paths[i].to_str().unwrap())
                        .collect::<Vec<_>>().join(" ") + "\n",
                    _ => String::new(),
                };
                proptest::prop_assert_eq!(out, expected_out.into_bytes());
            }
        }
    }

    #[test]
    fn cd_previous_can_retry_after_a_directory_is_restored() {
        let dir = Temp::new();
        let gone = dir.0.join("gone");
        let mut shell = Shell::new().unwrap();
        shell.cwd.clone_from(&dir.0);
        shell.previous_dir = Some(gone.clone());
        let args = ["-".to_owned()];
        let mut out = Vec::new();
        assert!(shell.cd(&args, &mut out, &mut Vec::new()).is_err());
        assert!(out.is_empty());
        assert_eq!(shell.cwd, dir.0);

        std::fs::create_dir(&gone).unwrap();
        assert_eq!(shell.cd(&args, &mut out, &mut Vec::new()).unwrap(), 0);
        assert_eq!(shell.cwd, gone);
        assert_eq!(shell.previous_dir.as_ref(), Some(&dir.0));
    }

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
