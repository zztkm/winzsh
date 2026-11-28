use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{self, PipeWriter, Write},
    path::Path,
    process::{Child, Stdio},
    thread::{self, JoinHandle},
};

use crate::{
    state::Shell,
    syntax::{self, Command, Condition, Redirect, Word},
};

pub const BUILTINS: &[&str] = &[
    "alias", "cd", "echo", "exit", "export", "ls", "pwd", "which",
];

enum Output {
    Stdout,
    Stderr,
    Pipe(PipeWriter),
    File(File),
}
impl Output {
    fn stdio(self) -> Stdio {
        match self {
            Self::Stdout | Self::Stderr => Stdio::inherit(),
            Self::Pipe(p) => p.into(),
            Self::File(f) => f.into(),
        }
    }

    fn writer(self) -> Box<dyn Write> {
        match self {
            Self::Stdout => Box::new(io::stdout()),
            Self::Stderr => Box::new(io::stderr()),
            Self::Pipe(p) => Box::new(p),
            Self::File(f) => Box::new(f),
        }
    }
}

enum Running {
    Child(Child),
    Builtin(JoinHandle<i32>),
    Done(i32),
}
impl Running {
    fn wait(self) -> i32 {
        match self {
            Self::Child(mut child) => match child.wait() {
                Ok(status) => {
                    let code = status.code().unwrap_or(1);
                    if code as u32 == 0xC000_013A {
                        130
                    } else {
                        code
                    }
                }
                Err(e) => {
                    eprintln!("winzsh: wait: {e}");
                    1
                }
            },
            Self::Builtin(handle) => handle.join().unwrap_or(1),
            Self::Done(code) => code,
        }
    }
}

fn report(err: &mut dyn Write, command: &str, error: impl std::fmt::Display, code: i32) -> i32 {
    let _ = writeln!(err, "winzsh: {command}: {error}");
    code
}

fn output_file(path: &Path, append: bool) -> io::Result<Output> {
    OpenOptions::new()
        .write(true)
        .create(true)
        .append(append)
        .truncate(!append)
        .open(path)
        .map(Output::File)
}

impl Shell {
    fn expand(&self, word: &Word) -> String {
        word.expand(|key| self.get(key).to_owned())
    }

    fn arguments(&self, words: &[Word]) -> Result<Vec<String>, &'static str> {
        let mut args: Vec<_> = words.iter().map(|w| self.expand(w)).collect();
        let mut seen = BTreeSet::new();
        while let Some((_, words)) = self.aliases.get(&args[0]) {
            if !seen.insert(args[0].clone()) {
                return Err("alias cycle");
            }
            args.splice(..1, words.iter().map(|w| self.expand(w)));
        }
        Ok(args)
    }

    fn start(
        &mut self,
        command: Command,
        mut input: Stdio,
        mut output: Output,
        isolated: bool,
    ) -> Running {
        let mut error = Output::Stderr;
        for (op, word) in command.redirects {
            let path = self.path(self.expand(&word));
            let result = match op {
                Redirect::Input => File::open(&path).map(|f| input = f.into()),
                Redirect::Output { append } => output_file(&path, append).map(|f| output = f),
                Redirect::Error { append } => output_file(&path, append).map(|f| error = f),
            };
            if let Err(e) = result {
                return Running::Done(report(&mut error.writer(), &path.to_string_lossy(), e, 1));
            }
        }

        let args = match self.arguments(&command.words) {
            Ok(args) => args,
            Err(e) => return Running::Done(report(&mut error.writer(), "alias", e, 1)),
        };
        let name = &args[0];
        if BUILTINS.contains(&name.as_str()) {
            drop(input); // None of the builtins consume stdin.
            if isolated {
                let mut shell = self.clone();
                return match thread::Builder::new()
                    .spawn(move || shell.builtin(&args, &mut output.writer(), &mut error.writer()))
                {
                    Ok(handle) => Running::Builtin(handle),
                    Err(e) => Running::Done(report(&mut io::stderr(), "pipeline worker", e, 1)),
                };
            }
            return Running::Done(self.builtin(&args, &mut output.writer(), &mut error.writer()));
        }

        let Some(path) = self.resolve(name) else {
            return Running::Done(report(
                &mut error.writer(),
                name,
                "command not found (scripts require an explicit interpreter)",
                127,
            ));
        };
        // Preserve a redirected stderr for reporting CreateProcess failures as well.
        let child_stderr = match &error {
            Output::File(file) => file.try_clone().map(Stdio::from),
            _ => Ok(Stdio::inherit()),
        };
        match child_stderr.and_then(|stderr| {
            self.external(&path, &args[1..])
                .stdin(input)
                .stdout(output.stdio())
                .stderr(stderr)
                .spawn()
        }) {
            Ok(child) => Running::Child(child),
            Err(e) => Running::Done(report(&mut error.writer(), name, e, 126)),
        }
    }

    fn pipeline(&mut self, pipeline: Vec<Command>) -> io::Result<i32> {
        let isolated = pipeline.len() > 1;
        let mut pipes = (1..pipeline.len())
            .map(|_| io::pipe())
            .collect::<io::Result<Vec<_>>>()?
            .into_iter();
        let mut input = Stdio::inherit();
        let mut running = Vec::new();
        for command in pipeline {
            let (output, next_input) = match pipes.next() {
                Some((read, write)) => (Output::Pipe(write), read.into()),
                None => (Output::Stdout, Stdio::inherit()),
            };
            running.push(self.start(command, input, output, isolated));
            input = next_input;
        }
        let mut status = 0;
        for runner in running {
            status = runner.wait();
        }
        Ok(status)
    }

    pub fn run_line(&mut self, line: &str) {
        let program = match syntax::parse(line) {
            Ok(program) => program,
            Err(e) => {
                self.status = report(&mut io::stderr(), "syntax", e, 2);
                return;
            }
        };
        for (condition, pipeline) in program {
            if self.exit.is_some() {
                break;
            }
            if match condition {
                Condition::Always => true,
                Condition::Success => self.status == 0,
                Condition::Failure => self.status != 0,
            } {
                self.status = match self.pipeline(pipeline) {
                    Ok(status) => status,
                    Err(e) => report(&mut io::stderr(), "pipe", e, 1),
                };
            }
        }
    }

    fn builtin(&mut self, args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
        let name = &args[0];
        match self
            .builtin_inner(name, &args[1..], out, err)
            .and_then(|status| {
                out.flush()?;
                Ok(status)
            }) {
            Ok(status) => status,
            Err(e) => report(err, name, e, 1),
        }
    }

    fn builtin_inner(
        &mut self,
        name: &str,
        args: &[String],
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> io::Result<i32> {
        match name {
            "cd" => match args {
                [] if !self.get("USERPROFILE").is_empty() => {
                    self.cwd = self.directory(self.get("USERPROFILE"))?;
                }
                [path] if !path.is_empty() => self.cwd = self.directory(path)?,
                _ => return Ok(report(err, name, "usage: cd [directory]", 2)),
            },
            "pwd" => {
                if !args.is_empty() {
                    return Ok(report(err, name, "usage: pwd", 2));
                }
                writeln!(out, "{}", self.cwd.display())?;
            }
            "echo" => writeln!(out, "{}", args.join(" "))?,
            "ls" => {
                let mut status = 0;
                let paths: Vec<_> = if args.is_empty() {
                    vec![self.cwd.clone()]
                } else {
                    args.iter().map(|a| self.path(a)).collect()
                };
                for path in paths {
                    if let Err(e) = list(&path, out) {
                        status = report(err, &path.to_string_lossy(), e, 1);
                    }
                }
                return Ok(status);
            }
            "which" => {
                if args.is_empty() {
                    return Ok(report(err, name, "usage: which command ...", 2));
                }
                let mut status = 0;
                for arg in args {
                    if let Some((value, _)) = self.aliases.get(arg) {
                        writeln!(out, "{arg}: alias for {value}")?;
                    } else if BUILTINS.contains(&arg.as_str()) {
                        writeln!(out, "{arg}: builtin")?;
                    } else if let Some(path) = self.resolve(arg) {
                        writeln!(out, "{}", path.display())?;
                    } else {
                        status = report(err, arg, "command not found", 1);
                    }
                }
                return Ok(status);
            }
            "alias" => {
                if args.is_empty() {
                    for (key, (value, _)) in &self.aliases {
                        writeln!(out, "{key}={value}")?;
                    }
                }
                for arg in args {
                    if let Some((key, value)) = arg.split_once('=') {
                        if key.is_empty() || key.chars().any(char::is_whitespace) {
                            return Ok(report(err, name, "invalid alias name", 2));
                        }
                        match syntax::alias_words(value) {
                            Ok(words) => {
                                self.aliases.insert(key.into(), (value.into(), words));
                            }
                            Err(e) => return Ok(report(err, name, e, 2)),
                        }
                    } else if let Some((value, _)) = self.aliases.get(arg) {
                        writeln!(out, "{arg}={value}")?;
                    } else {
                        return Ok(report(err, name, format_args!("{arg}: not defined"), 1));
                    }
                }
            }
            "export" => {
                if args.is_empty() {
                    for (key, value) in &self.env {
                        writeln!(out, "{key}={value}")?;
                    }
                }
                for arg in args {
                    if let Some((key, value)) = arg.split_once('=') {
                        if key.is_empty() || key.contains('\0') || value.contains('\0') {
                            return Ok(report(err, name, "invalid environment assignment", 2));
                        }
                        self.env.insert(key.to_uppercase(), value.into());
                    } else {
                        return Ok(report(err, name, "usage: export NAME=value ...", 2));
                    }
                }
            }
            "exit" => {
                let code = match args {
                    [] => Some(self.status),
                    [code] => code.parse().ok(),
                    _ => None,
                };
                let Some(code) = code else {
                    return Ok(report(err, name, "usage: exit [code]", 2));
                };
                self.exit = Some(code);
                return Ok(code);
            }
            _ => unreachable!(),
        }
        Ok(0)
    }
}

fn list(path: &Path, out: &mut dyn Write) -> io::Result<()> {
    if path.metadata()?.is_dir() {
        let mut entries = fs::read_dir(path)?.collect::<io::Result<Vec<_>>>()?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let suffix = if entry.file_type()?.is_dir() {
                "\\"
            } else {
                ""
            };
            writeln!(out, "{}{suffix}", entry.file_name().to_string_lossy())?;
        }
    } else {
        writeln!(out, "{}", path.display())?;
    }
    Ok(())
}
