//! Small, shell-friendly implementations of common utilities.
//!
//! Every utility is exposed through the same contract:
//! `fn(&[String], &mut Io<'_>) -> io::Result<i32>`, where the returned integer
//! is the exit status. The shell dispatches to these in-process (connecting
//! them to pipes and redirections via [`Io`]), and the `src/bin/*` wrappers
//! expose the same code as standalone commands.

pub mod cat;
pub mod cp;
pub mod echo;
pub mod ls;
pub mod mkdir;
pub mod mv;
pub mod pwd;
pub mod rm;
pub mod touch;

use std::io::{self, Read, Write};

/// Standard I/O streams passed to every coreutil.
///
/// Using trait objects lets the shell wire in-process utilities directly into
/// OS pipes or file redirections, and lets unit tests capture output in memory.
pub struct Io<'a> {
    pub stdin: &'a mut dyn Read,
    pub stdout: &'a mut dyn Write,
    pub stderr: &'a mut dyn Write,
}

impl<'a> Io<'a> {
    /// Construct an [`Io`] bundle from explicit reader/writer handles.
    pub fn new(
        stdin: &'a mut dyn Read,
        stdout: &'a mut dyn Write,
        stderr: &'a mut dyn Write,
    ) -> Self {
        Self {
            stdin,
            stdout,
            stderr,
        }
    }
}

/// Signature implemented by every coreutil.
pub type RunFn = fn(&[String], &mut Io<'_>) -> io::Result<i32>;

/// Sorted list of all utilities provided by this crate.
pub const BUILTINS: &[&str] = &[
    "cat", "cp", "echo", "ls", "mkdir", "mv", "pwd", "rm", "touch",
];

/// Look up a utility by name. Returns `None` if it is not a built-in.
pub fn dispatch(name: &str) -> Option<RunFn> {
    match name {
        "cat" => Some(cat::run),
        "cp" => Some(cp::run),
        "echo" => Some(echo::run),
        "ls" => Some(ls::run),
        "mkdir" => Some(mkdir::run),
        "mv" => Some(mv::run),
        "pwd" => Some(pwd::run),
        "rm" => Some(rm::run),
        "touch" => Some(touch::run),
        _ => None,
    }
}

/// Whether `name` is a utility provided by this crate.
pub fn is_builtin(name: &str) -> bool {
    dispatch(name).is_some()
}

/// Run a utility in-process using the provided [`Io`] streams.
///
/// Returns [`io::ErrorKind::NotFound`] when `name` is not a built-in, so the
/// shell can fall back to an external command.
pub fn run_with(name: &str, args: &[String], io: &mut Io<'_>) -> io::Result<i32> {
    match dispatch(name) {
        Some(run) => run(args, io),
        None => Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("no such built-in: {name}"),
        )),
    }
}

/// Run a utility in-process connected to the process's standard I/O streams.
pub fn run(name: &str, args: &[String]) -> io::Result<i32> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let stderr = io::stderr();
    let mut stdin_lock = stdin.lock();
    let mut stdout_lock = stdout.lock();
    let mut stderr_lock = stderr.lock();
    let mut stdio = Io::new(&mut stdin_lock, &mut stdout_lock, &mut stderr_lock);
    run_with(name, args, &mut stdio)
}

/// Entry point shared by all standalone binaries.
///
/// Reads arguments from the process environment, runs the named utility and
/// exits with its status.
pub fn cli(name: &str) -> ! {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match run(name, &args) {
        Ok(code) => code,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => 0,
        Err(e) => {
            eprintln!("{name}: {e}");
            1
        }
    };
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_builtins() {
        for &name in BUILTINS {
            assert!(is_builtin(name), "{name} should be registered in dispatch");
        }
        assert!(!is_builtin("definitely-not-a-builtin"));
    }

    #[test]
    fn unknown_utility_is_not_found() {
        let mut stdin = io::empty();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut io = Io::new(&mut stdin, &mut stdout, &mut stderr);
        let err = run_with("nope", &[], &mut io).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }
}
