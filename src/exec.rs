use std::{
    collections::BTreeSet,
    fmt,
    fs::{self, File, OpenOptions},
    io::{self, BufWriter, Write},
    os::windows::io::OwnedHandle,
    path::Path,
    process::{Child, Stdio},
    sync::Arc,
    thread::{self, JoinHandle},
};

use crate::{
    VERSION_LINE, console, run_file,
    state::Shell,
    syntax::{self, Command, Condition, Program, Redirect, Word, input::Item},
};

mod dirs;
mod files;
mod filters;
mod functions;

pub(crate) fn is_filter(name: &str) -> bool {
    matches!(name, "cat" | "head" | "tail")
}

pub const BUILTINS: &[&str] = &[
    "alias", "bindkey", "cat", "cd", "clear", "cp", "dirs", "echo", "exit", "export", "head", "ls",
    "mkdir", "mv", "popd", "pushd", "pwd", "rm", "rmdir", "source", "tail", "touch", "unalias",
    "unset", "version", "which",
];

// The command reader owns stdin in stdin-script mode. That default must
// propagate into source and pipeline stages just like a redirected file.
#[derive(Clone, Default)]
enum Input {
    #[default]
    Inherit,
    // A filter child inherits the parent stage's single-use stdin.
    InheritOnce,
    Null,
    File {
        file: Arc<File>,
        single_use: bool,
    },
}

impl Input {
    fn for_stage(file: File) -> Self {
        Self::File {
            file: file.into(),
            single_use: true,
        }
    }

    fn for_compound(&self) -> Self {
        match self {
            Self::File { file, .. } => Self::File {
                file: file.clone(),
                single_use: false,
            },
            Self::InheritOnce => Self::Inherit,
            _ => self.clone(),
        }
    }

    fn is_single_use(&self) -> bool {
        matches!(
            self,
            Self::InheritOnce
                | Self::File {
                    single_use: true,
                    ..
                }
        )
    }

    fn stdio(&self) -> io::Result<Stdio> {
        match self {
            Self::Inherit | Self::InheritOnce => Ok(Stdio::inherit()),
            Self::Null => Ok(Stdio::null()),
            Self::File { file, .. } => file.try_clone().map(Stdio::from),
        }
    }
}

// None inherits the process output stream. Sourced commands share the same open files
// (and file offsets) unless they override a stream with a pipe or redirection.
#[derive(Clone, Default)]
pub struct Streams {
    // The editor ignores Ctrl+C in the parent. Run filters in a copy of this
    // executable so blocking console reads can still be interrupted by Windows.
    foreground_filters: bool,
    input: Input,
    output: Option<Arc<File>>,
    error: Option<Arc<File>>,
}

impl Streams {
    pub fn interactive() -> Self {
        Self {
            foreground_filters: true,
            ..Self::default()
        }
    }

    pub fn for_stdin_script() -> Self {
        Self {
            input: Input::Null,
            ..Self::default()
        }
    }

    pub fn for_filter(single_use_input: bool) -> Self {
        Self {
            input: if single_use_input {
                Input::InheritOnce
            } else {
                Input::Inherit
            },
            ..Self::default()
        }
    }

    fn for_compound(&self) -> Self {
        Self {
            // A compound command can share its input with multiple children.
            input: self.input.for_compound(),
            ..self.clone()
        }
    }

    fn writer<'a>(file: &'a Option<Arc<File>>, default: impl Write + 'a) -> Box<dyn Write + 'a> {
        match file.as_deref() {
            Some(f) => Box::new(f),
            None => Box::new(default),
        }
    }

    fn stderr(&self) -> Box<dyn Write + '_> {
        Self::writer(&self.error, io::stderr())
    }

    fn spawn(&self, mut child: std::process::Command) -> io::Result<Child> {
        child
            .stdin(self.input.stdio()?)
            .stdout(Self::stdio(&self.output)?)
            .stderr(Self::stdio(&self.error)?)
            .spawn()
    }

    fn stdio(file: &Option<Arc<File>>) -> io::Result<Stdio> {
        match file {
            Some(f) => f.try_clone().map(Stdio::from),
            None => Ok(Stdio::inherit()),
        }
    }
}

enum Running {
    Child(Child),
    Worker(JoinHandle<i32>),
    Done(i32),
}
impl Running {
    fn worker(run: impl FnOnce() -> i32 + Send + 'static) -> Self {
        match thread::Builder::new().spawn(run) {
            Ok(handle) => Self::Worker(handle),
            Err(e) => Self::Done(report(&mut io::stderr(), "pipeline worker", e, 1)),
        }
    }

    fn wait(self, err: &mut dyn Write) -> i32 {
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
                Err(e) => report(err, "wait", e, 1),
            },
            Self::Worker(handle) => handle.join().unwrap_or(1),
            Self::Done(code) => code,
        }
    }
}

fn report(err: &mut dyn Write, command: &str, error: impl std::fmt::Display, code: i32) -> i32 {
    let _ = writeln!(err, "winzsh: {command}: {error}");
    code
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

fn output_file(path: &Path, append: bool) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create(true)
        .append(append)
        .truncate(!append)
        .open(path)
}

enum ExpansionError {
    Deferred,
    Substitution(i32),
}

struct Expanded {
    // Alias cycles are still reported after redirects, like command lookup errors.
    args: Option<Vec<String>>,
    redirects: Vec<(Redirect, String)>,
}

impl Shell {
    fn expand_command(
        &self,
        command: &Command,
        streams: &Streams,
        defer_substitutions: bool,
    ) -> Result<Expanded, ExpansionError> {
        let expand = |word: &Word| {
            word.expand_with(
                self.home(),
                |key| self.get(key).to_owned(),
                |program| {
                    if defer_substitutions {
                        Err(ExpansionError::Deferred)
                    } else {
                        self.substitute(program, streams)
                            .map_err(ExpansionError::Substitution)
                    }
                },
            )
        };
        // Resolve every operand before opening any redirect. A later failed
        // substitution must not create or truncate an earlier output file.
        let redirects = command
            .redirects
            .iter()
            .map(|(op, word)| Ok((*op, expand(word)?)))
            .collect::<Result<_, _>>()?;
        let expand_words = |words: &[Word]| words.iter().map(expand).collect::<Result<Vec<_>, _>>();
        let mut args = expand_words(&command.words)?;
        let mut seen = BTreeSet::new();
        while let Some((_, words)) = self.aliases.get(&args[0]) {
            if !seen.insert(args[0].clone()) {
                return Ok(Expanded {
                    args: None,
                    redirects,
                });
            }
            args.splice(..1, expand_words(words)?);
        }
        Ok(Expanded {
            args: Some(args),
            redirects,
        })
    }

    fn start(&mut self, command: &Command, mut streams: Streams, isolated: bool) -> Running {
        let expanded = match self.expand_command(command, &streams, isolated) {
            Ok(expanded) => expanded,
            Err(ExpansionError::Substitution(status)) => return Running::Done(status),
            Err(ExpansionError::Deferred) => {
                // The first pass did not execute any substitutions or open
                // files. Run this stage independently so downstream stages
                // can start while a substitution is waiting for input or I/O.
                let mut shell = self.clone();
                let command = command.clone();
                let error = streams.error.clone();
                return Running::worker(move || {
                    shell
                        .start(&command, streams, false)
                        .wait(&mut Streams::writer(&error, io::stderr()))
                });
            }
        };
        for (op, value) in expanded.redirects {
            let path = self.path(value);
            let result = match op {
                Redirect::Input => File::open(&path).map(|f| streams.input = Input::for_stage(f)),
                Redirect::Output { append } => {
                    output_file(&path, append).map(|f| streams.output = Some(f.into()))
                }
                Redirect::Error { append } => {
                    output_file(&path, append).map(|f| streams.error = Some(f.into()))
                }
            };
            if let Err(e) = result {
                return Running::Done(report(&mut streams.stderr(), &path.to_string_lossy(), e, 1));
            }
        }

        let Some(args) = expanded.args else {
            return Running::Done(report(&mut streams.stderr(), "alias", "alias cycle", 1));
        };
        let name = &args[0];
        if streams.foreground_filters && is_filter(name) {
            let child = std::env::current_exe().and_then(|exe| {
                let mut child = self.external(&exe, &[])?;
                let mode = if streams.input.is_single_use() {
                    "--builtin-filter-single-use-input"
                } else {
                    "--builtin-filter"
                };
                child.arg(mode).args(&args);
                streams.spawn(child)
            });
            return match child {
                Ok(child) => Running::Child(child),
                Err(e) => Running::Done(report(&mut streams.stderr(), name, e, 126)),
            };
        }
        let is_builtin = BUILTINS.contains(&name.as_str());
        if is_builtin || self.functions.contains_key(name) {
            let invoke = move |shell: &mut Shell| {
                if is_builtin {
                    shell.builtin(&args, &streams)
                } else if args.len() != 1 {
                    report(
                        &mut streams.stderr(),
                        &args[0],
                        "function takes no arguments",
                        2,
                    )
                } else {
                    shell.call_function(&args[0], &streams)
                }
            };
            if isolated {
                let mut shell = self.clone();
                return Running::worker(move || invoke(&mut shell));
            }
            return Running::Done(invoke(self));
        }

        let Some(path) = self.resolve(name) else {
            return Running::Done(report(
                &mut streams.stderr(),
                name,
                "command not found",
                127,
            ));
        };
        match self
            .external(&path, &args[1..])
            .and_then(|child| streams.spawn(child))
        {
            Ok(child) => Running::Child(child),
            Err(e) => Running::Done(report(&mut streams.stderr(), name, e, 126)),
        }
    }

    fn pipeline(&mut self, pipeline: &[Command], streams: &Streams) -> io::Result<i32> {
        let isolated = pipeline.len() > 1;
        let mut pipes = (1..pipeline.len())
            .map(|_| io::pipe())
            .collect::<io::Result<Vec<_>>>()?
            .into_iter();
        let mut input = streams.input.clone();
        let mut running = Vec::new();
        for command in pipeline {
            let mut stage = Streams {
                input: std::mem::take(&mut input),
                ..streams.clone()
            };
            if let Some((read, write)) = pipes.next() {
                stage.output = Some(Arc::new(File::from(OwnedHandle::from(write))));
                input = Input::for_stage(File::from(OwnedHandle::from(read)));
            }
            running.push(self.start(command, stage, isolated));
        }
        let mut status = 0;
        for runner in running {
            status = runner.wait(&mut streams.stderr());
        }
        Ok(status)
    }

    // Blank, comment-only and unfinished lines do not supply a script exit status.
    pub fn run_item(
        &mut self,
        item: syntax::SyntaxResult<Item>,
        streams: &Streams,
        location: Option<fmt::Arguments<'_>>,
    ) -> Option<i32> {
        let error = match item {
            Ok(Item::Pending) => return None,
            Ok(Item::Program(program)) => return self.run_program(&program, streams),
            Ok(Item::Function(name, _)) if BUILTINS.contains(&name.as_str()) => {
                "a function cannot replace a builtin"
            }
            Ok(Item::Function(name, program)) => {
                self.functions.insert(name, Arc::new(program));
                self.status = 0;
                return Some(0);
            }
            Err(e) => e,
        };
        let label = location.map(|at| format!("{at}: syntax"));
        self.status = report(
            &mut streams.stderr(),
            label.as_deref().unwrap_or("syntax"),
            error,
            2,
        );
        Some(self.status)
    }

    fn run_program(&mut self, program: &Program, streams: &Streams) -> Option<i32> {
        if program.is_empty() {
            return None;
        }
        for (condition, pipeline) in program {
            if self.exit.is_some() {
                break;
            }
            if match condition {
                Condition::Always => true,
                Condition::Success => self.status == 0,
                Condition::Failure => self.status != 0,
            } {
                self.status = match self.pipeline(pipeline, streams) {
                    Ok(status) => status,
                    Err(e) => report(&mut streams.stderr(), "pipe", e, 1),
                };
            }
        }
        Some(self.status)
    }

    pub(crate) fn builtin(&mut self, args: &[String], streams: &Streams) -> i32 {
        let name = &args[0];
        let mut err = streams.stderr();
        let mut out = Streams::writer(&streams.output, io::stdout());
        match self
            .builtin_inner(name, &args[1..], streams, &mut out, &mut err)
            .and_then(|status| {
                out.flush()?;
                Ok(status)
            }) {
            Ok(status) => status,
            Err(e) => report(&mut err, name, e, 1),
        }
    }

    fn mkdir(&self, mut args: &[String], err: &mut dyn Write) -> i32 {
        const USAGE: &str = "usage: mkdir [-p] [--] DIR...";
        let mut parents = false;
        while let [option, rest @ ..] = args {
            match option.as_str() {
                "-p" => parents = true,
                "--" => {
                    args = rest;
                    break;
                }
                flag if flag != "-" && flag.starts_with('-') => {
                    return report(err, "mkdir", USAGE, 2);
                }
                _ => break,
            }
            args = rest;
        }
        if args.is_empty() {
            return report(err, "mkdir", USAGE, 2);
        }

        let mut status = 0;
        for dir in args {
            if dir.is_empty() {
                status = report(err, "mkdir", "empty directory name", 1);
                continue;
            }
            let path = self.path(dir);
            let result = if parents {
                fs::create_dir_all(path)
            } else {
                fs::create_dir(path)
            };
            if let Err(e) = result {
                status = report(err, "mkdir", format_args!("{dir}: {e}"), 1);
            }
        }
        status
    }

    fn builtin_inner(
        &mut self,
        name: &str,
        args: &[String],
        streams: &Streams,
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> io::Result<i32> {
        match name {
            "source" => {
                let [path] = args else {
                    return Ok(report(err, name, "usage: source FILE", 2));
                };
                if self.source_depth >= 32 {
                    return Ok(report(err, name, "source nesting limit exceeded", 1));
                }
                let path = self.path(path);
                let inner = streams.for_compound();
                self.source_depth += 1;
                let result = run_file(self, &path, &inner);
                self.source_depth -= 1;
                return Ok(match result {
                    Ok(()) => self.status,
                    Err(e) => report(err, name, e, 1),
                });
            }
            "bindkey" => {
                let [key, function] = args else {
                    return Ok(report(err, name, "usage: bindkey KEY FUNCTION", 2));
                };
                let Some(key) = console::binding_key(key) else {
                    return Ok(report(err, name, "unsupported or reserved key", 2));
                };
                if !self.functions.contains_key(function) {
                    return Ok(report(
                        err,
                        name,
                        format_args!("{function}: function not defined"),
                        1,
                    ));
                }
                self.bindings.insert(key, function.clone());
            }
            "version" => {
                if !args.is_empty() {
                    return Ok(report(err, name, "usage: version", 2));
                }
                writeln!(out, "{VERSION_LINE}")?;
            }
            "clear" => {
                if !args.is_empty() {
                    return Ok(report(err, name, "usage: clear", 2));
                }
                if streams.output.is_none() {
                    console::clear()?;
                }
            }
            "cd" => return self.cd(args, out, err),
            "pushd" | "popd" | "dirs" => return self.directory_stack(name, args, out, err),
            "pwd" => {
                if !args.is_empty() {
                    return Ok(report(err, name, "usage: pwd", 2));
                }
                writeln!(out, "{}", self.cwd.display())?;
            }
            "echo" => writeln!(out, "{}", args.join(" "))?,
            name if is_filter(name) => {
                return Ok(filters::run(self, name, args, streams, out, err));
            }
            "touch" | "rm" | "rmdir" => return Ok(files::maintain(self, name, args, err)),
            "cp" | "mv" => return Ok(files::transfer(self, name, args, err)),
            "mkdir" => return Ok(self.mkdir(args, err)),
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
                    } else if self.functions.contains_key(arg) {
                        writeln!(out, "{arg}: function")?;
                    } else if let Some(path) = self.resolve(arg) {
                        writeln!(out, "{}", path.display())?;
                    } else {
                        status = report(err, arg, "command not found", 1);
                    }
                }
                return Ok(status);
            }
            "unalias" => {
                if matches!(args, [all] if all == "-a") {
                    self.aliases.clear();
                    return Ok(0);
                }
                let names = match args.split_first() {
                    Some((end, rest)) if end == "--" && !rest.is_empty() => rest,
                    Some((first, _)) if !first.starts_with('-') => args,
                    _ => {
                        return Ok(report(
                            err,
                            name,
                            "usage: unalias [--] NAME... | unalias -a",
                            2,
                        ));
                    }
                };
                let mut status = 0;
                for key in names {
                    if self.aliases.remove(key).is_none() {
                        status = report(err, name, format_args!("{key}: not defined"), 1);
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
            "unset" => {
                let names = match args.split_first() {
                    Some((end, names)) if end == "--" => names,
                    Some((flag, _)) if flag.starts_with('-') => {
                        return Ok(report(err, name, "usage: unset [--] [NAME...]", 2));
                    }
                    _ => args,
                };
                // Match the names export can set, including Windows names
                // that aren't shell identifiers. Reject invalid input first.
                if names
                    .iter()
                    .any(|key| key.is_empty() || key.contains(['=', '\0']))
                {
                    return Ok(report(err, name, "invalid environment name", 2));
                }
                for key in names {
                    self.env.remove(&key.to_uppercase());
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
        let mut entries = fs::read_dir(path)?
            .map(|entry| {
                let entry = entry?;
                Ok((entry.file_name(), entry.file_type()?.is_dir()))
            })
            .collect::<io::Result<Vec<_>>>()?;
        entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let mut out = BufWriter::new(out);
        for (name, directory) in entries {
            let suffix = if directory { "\\" } else { "" };
            writeln!(out, "{}{suffix}", name.to_string_lossy())?;
        }
        out.flush()?;
    } else {
        writeln!(out, "{}", path.display())?;
    }
    Ok(())
}
