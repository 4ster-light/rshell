//! Shell built-ins that mutate or inspect shell state.
//!
//! These intentionally live in the shell crate rather than `coreutils`: a
//! child process cannot change its parent's working directory, alter its
//! environment table, or terminate the shell.

use crate::parser::is_valid_var_name;
use crate::state::ShellState;
use coreutils::Io;
use std::env;
use std::io;
use std::path::PathBuf;

/// What the shell should do after a built-in runs.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Continue(i32),
    Exit(i32),
}

/// Signature implemented by every shell built-in.
pub type RunFn = fn(&[String], &mut ShellState, &mut Io<'_>) -> io::Result<Outcome>;

/// Sorted list of shell built-ins.
pub const BUILTINS: &[&str] = &["..", "cd", "exit", "export", "help", "type", "unset", "~"];

/// Look up a built-in by name. Returns `None` if it is not a shell built-in.
pub fn dispatch(name: &str) -> Option<RunFn> {
    match name {
        "cd" => Some(cd),
        "exit" => Some(exit),
        "export" => Some(export),
        "help" => Some(help),
        "type" => Some(type_cmd),
        "unset" => Some(unset),
        "~" => Some(go_home),
        ".." => Some(go_parent),
        _ => None,
    }
}

/// Whether `name` is a shell built-in.
pub fn is_builtin(name: &str) -> bool {
    dispatch(name).is_some()
}

/// Run a shell built-in.
pub fn run(
    name: &str,
    args: &[String],
    state: &mut ShellState,
    io: &mut Io<'_>,
) -> io::Result<Outcome> {
    match dispatch(name) {
        Some(run) => run(args, state, io),
        None => Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("no such shell built-in: {name}"),
        )),
    }
}

fn exit(args: &[String], state: &mut ShellState, io: &mut Io<'_>) -> io::Result<Outcome> {
    let code = match args.first() {
        None => state.last_status,
        Some(raw) => match raw.parse::<i32>() {
            Ok(n) => n,
            Err(_) => {
                writeln!(io.stderr, "exit: {raw}: numeric argument required")?;
                2
            }
        },
    };
    Ok(Outcome::Exit(code))
}

fn cd(args: &[String], state: &mut ShellState, io: &mut Io<'_>) -> io::Result<Outcome> {
    let status = match args.first() {
        None => change_dir("~", state, io)?,
        Some(dir) => change_dir(dir, state, io)?,
    };
    Ok(Outcome::Continue(status))
}

fn go_home(_args: &[String], state: &mut ShellState, io: &mut Io<'_>) -> io::Result<Outcome> {
    let status = change_dir("~", state, io)?;
    Ok(Outcome::Continue(status))
}

fn go_parent(_args: &[String], state: &mut ShellState, io: &mut Io<'_>) -> io::Result<Outcome> {
    let status = change_dir("..", state, io)?;
    Ok(Outcome::Continue(status))
}

fn change_dir(dir: &str, state: &mut ShellState, io: &mut Io<'_>) -> io::Result<i32> {
    let previous = env::current_dir().ok();
    let mut print_target = false;

    let path = if dir == "-" {
        match state.old_pwd.clone() {
            Some(old) => {
                print_target = true;
                old
            }
            None => {
                writeln!(io.stderr, "cd: OLDPWD not set")?;
                return Ok(1);
            }
        }
    } else if dir == "~" || dir.starts_with("~/") {
        match state.get_var("HOME") {
            Some(home) => {
                if dir == "~" {
                    PathBuf::from(home)
                } else {
                    PathBuf::from(home).join(&dir[2..])
                }
            }
            None => {
                writeln!(io.stderr, "cd: HOME not set")?;
                return Ok(1);
            }
        }
    } else {
        PathBuf::from(dir)
    };

    if let Err(e) = env::set_current_dir(&path) {
        writeln!(io.stderr, "cd: {dir}: {e}")?;
        return Ok(1);
    }

    if let Some(prev) = previous {
        state.set_var("OLDPWD".to_string(), prev.to_string_lossy().into_owned());
        state.old_pwd = Some(prev);
    }
    if let Ok(cwd) = env::current_dir() {
        state.set_var("PWD".to_string(), cwd.to_string_lossy().into_owned());
        if print_target {
            writeln!(io.stdout, "{}", cwd.display())?;
            io.stdout.flush()?;
        }
    }

    Ok(0)
}

fn export(args: &[String], state: &mut ShellState, io: &mut Io<'_>) -> io::Result<Outcome> {
    if args.is_empty() {
        for (k, v) in state.effective_env() {
            writeln!(io.stdout, "export {k}={v}")?;
        }
        io.stdout.flush()?;
        return Ok(Outcome::Continue(0));
    }

    let mut status = 0;
    for arg in args {
        if let Some((key, val)) = arg.split_once('=') {
            if !is_valid_var_name(key) {
                writeln!(io.stderr, "export: '{arg}': not a valid identifier")?;
                status = 1;
                continue;
            }
            state.set_var(key.to_string(), val.to_string());
        } else if !is_valid_var_name(arg) {
            writeln!(io.stderr, "export: '{arg}': not a valid identifier")?;
            status = 1;
        }
    }

    Ok(Outcome::Continue(status))
}

fn unset(args: &[String], state: &mut ShellState, io: &mut Io<'_>) -> io::Result<Outcome> {
    let mut status = 0;
    for arg in args {
        if !is_valid_var_name(arg) {
            writeln!(io.stderr, "unset: '{arg}': not a valid identifier")?;
            status = 1;
            continue;
        }
        state.unset_var(arg);
    }
    Ok(Outcome::Continue(status))
}

fn type_cmd(args: &[String], state: &mut ShellState, io: &mut Io<'_>) -> io::Result<Outcome> {
    let mut status = 0;
    for name in args {
        if is_builtin(name) {
            writeln!(io.stdout, "{name} is a shell builtin")?;
        } else if coreutils::is_builtin(name) {
            writeln!(io.stdout, "{name} is an in-process coreutil")?;
        } else if let Some(path) = state.find_in_path(name) {
            writeln!(io.stdout, "{name} is {}", path.display())?;
        } else {
            writeln!(io.stderr, "type: {name}: not found")?;
            status = 1;
        }
    }
    io.stdout.flush()?;
    Ok(Outcome::Continue(status))
}

fn help(_args: &[String], _state: &mut ShellState, io: &mut Io<'_>) -> io::Result<Outcome> {
    writeln!(io.stdout, "RShell built-ins: {}", BUILTINS.join(", "))?;
    writeln!(
        io.stdout,
        "In-process coreutils: {}",
        coreutils::BUILTINS.join(", ")
    )?;
    io.stdout.flush()?;
    Ok(Outcome::Continue(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_builtin(name: &str, args: &[&str], state: &mut ShellState) -> (Outcome, String, String) {
        let args: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        let mut stdin = io::empty();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut io_ctx = Io::new(&mut stdin, &mut stdout, &mut stderr);
        let outcome = run(name, &args, state, &mut io_ctx).unwrap();
        (
            outcome,
            String::from_utf8(stdout).unwrap(),
            String::from_utf8(stderr).unwrap(),
        )
    }

    #[test]
    fn knows_builtins() {
        for &name in BUILTINS {
            assert!(is_builtin(name), "{name} should be a built-in");
        }
        assert!(!is_builtin("echo"));
    }

    #[test]
    fn exit_uses_explicit_or_last_status() {
        let mut state = ShellState::new();
        state.last_status = 7;
        assert_eq!(run_builtin("exit", &[], &mut state).0, Outcome::Exit(7));
        assert_eq!(run_builtin("exit", &["0"], &mut state).0, Outcome::Exit(0));

        let (outcome, _, err) = run_builtin("exit", &["abc"], &mut state);
        assert_eq!(outcome, Outcome::Exit(2));
        assert!(err.contains("numeric argument required"));
    }

    #[test]
    fn export_and_unset_modify_shell_state() {
        let mut state = ShellState::new();
        let (outcome, _, err) = run_builtin("export", &["RSHELL_TEST_VAR=hello"], &mut state);
        assert_eq!(outcome, Outcome::Continue(0));
        assert!(err.is_empty());
        assert_eq!(state.get_var("RSHELL_TEST_VAR").as_deref(), Some("hello"));

        let (outcome, _, err) = run_builtin("unset", &["RSHELL_TEST_VAR"], &mut state);
        assert_eq!(outcome, Outcome::Continue(0));
        assert!(err.is_empty());
        assert_eq!(state.get_var("RSHELL_TEST_VAR"), None);
    }

    #[test]
    fn type_identifies_builtins_and_coreutils() {
        let mut state = ShellState::new();
        let (outcome, out, err) = run_builtin("type", &["cd", "echo"], &mut state);
        assert_eq!(outcome, Outcome::Continue(0));
        assert!(err.is_empty());
        assert!(out.contains("cd is a shell builtin"));
        assert!(out.contains("echo is an in-process coreutil"));
    }

    #[test]
    fn unknown_builtin_is_not_found() {
        let mut state = ShellState::new();
        let mut stdin = io::empty();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut io_ctx = Io::new(&mut stdin, &mut stdout, &mut stderr);
        let err = run("nope", &[], &mut state, &mut io_ctx).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }
}
