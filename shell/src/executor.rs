//! Command list, pipeline, and redirection executor.
//!
//! Connects any combination of shell built-ins, in-process `coreutils`, and
//! external `$PATH` binaries using real OS pipes (`std::io::pipe`) and scoped
//! threads so multi-stage pipelines never deadlock on pipe buffer limits.

use crate::builtins::{self, Outcome};
use crate::parser::{CommandList, ListOp, Pipeline, RedirectKind, SimpleCommand};
use crate::state::ShellState;
use coreutils::Io;
use std::fs::{File, OpenOptions};
use std::io::{self, PipeReader, PipeWriter, Read, Write};
use std::process::{Command, Stdio};

enum InputStream {
    Inherit,
    Pipe(PipeReader),
    File(File),
}

enum OutputStream {
    InheritStdout,
    InheritStderr,
    Pipe(PipeWriter),
    File(File),
}

impl InputStream {
    fn into_stdio(self) -> Stdio {
        match self {
            Self::Inherit => Stdio::inherit(),
            Self::Pipe(p) => Stdio::from(p),
            Self::File(f) => Stdio::from(f),
        }
    }

    fn as_reader(&mut self) -> Box<dyn Read + '_> {
        match self {
            Self::Inherit => Box::new(io::stdin()),
            Self::Pipe(p) => Box::new(p),
            Self::File(f) => Box::new(f),
        }
    }
}

impl OutputStream {
    fn into_stdio(self) -> Stdio {
        match self {
            Self::InheritStdout | Self::InheritStderr => Stdio::inherit(),
            Self::Pipe(p) => Stdio::from(p),
            Self::File(f) => Stdio::from(f),
        }
    }

    fn try_clone(&self) -> io::Result<Self> {
        match self {
            Self::InheritStdout => Ok(Self::InheritStdout),
            Self::InheritStderr => Ok(Self::InheritStderr),
            Self::Pipe(p) => Ok(Self::Pipe(p.try_clone()?)),
            Self::File(f) => Ok(Self::File(f.try_clone()?)),
        }
    }

    fn as_writer(&mut self) -> Box<dyn Write + '_> {
        match self {
            Self::InheritStdout => Box::new(io::stdout()),
            Self::InheritStderr => Box::new(io::stderr()),
            Self::Pipe(p) => Box::new(p),
            Self::File(f) => Box::new(f),
        }
    }
}

struct StageStreams {
    stdin: InputStream,
    stdout: OutputStream,
    stderr: OutputStream,
}

/// Execute a parsed [`CommandList`], updating `state.last_status`.
pub fn execute_list(list: &CommandList, state: &mut ShellState) -> Outcome {
    let mut outcome = execute_pipeline(&list.first, state);
    if matches!(outcome, Outcome::Exit(_)) {
        return outcome;
    }

    for (op, pipeline) in &list.rest {
        let should_run = match op {
            ListOp::Seq => true,
            ListOp::And => state.last_status == 0,
            ListOp::Or => state.last_status != 0,
        };
        if !should_run {
            continue;
        }
        outcome = execute_pipeline(pipeline, state);
        if matches!(outcome, Outcome::Exit(_)) {
            return outcome;
        }
    }

    outcome
}

fn execute_pipeline(pipeline: &Pipeline, state: &mut ShellState) -> Outcome {
    if pipeline.commands.len() == 1 {
        let outcome = execute_single(
            &pipeline.commands[0],
            state,
            StageStreams {
                stdin: InputStream::Inherit,
                stdout: OutputStream::InheritStdout,
                stderr: OutputStream::InheritStderr,
            },
        );
        match outcome {
            Outcome::Continue(code) => {
                state.last_status = code;
                Outcome::Continue(code)
            }
            Outcome::Exit(code) => {
                state.last_status = code;
                Outcome::Exit(code)
            }
        }
    } else {
        let code = execute_multi_stage(&pipeline.commands, state);
        state.last_status = code;
        Outcome::Continue(code)
    }
}

fn execute_multi_stage(commands: &[SimpleCommand], state: &ShellState) -> i32 {
    let n = commands.len();
    let mut pipes: Vec<(Option<PipeReader>, Option<PipeWriter>)> = Vec::with_capacity(n - 1);
    for _ in 0..(n - 1) {
        match io::pipe() {
            Ok((r, w)) => pipes.push((Some(r), Some(w))),
            Err(e) => {
                eprintln!("rshell: pipe failed: {e}");
                return 1;
            }
        }
    }

    let mut stage_streams = Vec::with_capacity(n);
    for i in 0..n {
        let stdin = if i == 0 {
            InputStream::Inherit
        } else {
            InputStream::Pipe(pipes[i - 1].0.take().expect("pipe reader"))
        };
        let stdout = if i + 1 == n {
            OutputStream::InheritStdout
        } else {
            OutputStream::Pipe(pipes[i].1.take().expect("pipe writer"))
        };
        stage_streams.push(StageStreams {
            stdin,
            stdout,
            stderr: OutputStream::InheritStderr,
        });
    }

    // Run every stage concurrently in scoped threads so pipe writers are
    // dropped on stage exit (signaling EOF downstream) and large outputs never
    // deadlock. Each stage gets a cloned ShellState (POSIX subshell semantics).
    let statuses: Vec<i32> = std::thread::scope(|scope| {
        let handles: Vec<_> = commands
            .iter()
            .zip(stage_streams)
            .map(|(cmd, streams)| {
                let mut stage_state = state.clone();
                scope.spawn(
                    move || match execute_single(cmd, &mut stage_state, streams) {
                        Outcome::Continue(code) | Outcome::Exit(code) => code,
                    },
                )
            })
            .collect();

        handles.into_iter().map(|h| h.join().unwrap_or(1)).collect()
    });

    *statuses.last().unwrap_or(&0)
}

fn execute_single(
    cmd: &SimpleCommand,
    state: &mut ShellState,
    mut streams: StageStreams,
) -> Outcome {
    let args: Vec<String> = cmd.args.iter().map(|w| w.expand(state)).collect();

    if let Err(e) = apply_redirects(&cmd.redirects, state, &mut streams) {
        let mut stderr = streams.stderr.as_writer();
        let _ = writeln!(stderr, "rshell: {e}");
        return Outcome::Continue(1);
    }

    let Some((program, rest)) = args.split_first() else {
        return Outcome::Continue(0);
    };
    if program.is_empty() {
        return Outcome::Continue(0);
    }

    // 1. Shell built-ins.
    if builtins::is_builtin(program) {
        let mut stdin = streams.stdin.as_reader();
        let mut stdout = streams.stdout.as_writer();
        let mut stderr = streams.stderr.as_writer();
        let mut io_ctx = Io::new(&mut *stdin, &mut *stdout, &mut *stderr);
        return match builtins::run(program, rest, state, &mut io_ctx) {
            Ok(outcome) => outcome,
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Outcome::Continue(0),
            Err(e) => {
                let _ = writeln!(io_ctx.stderr, "rshell: {program}: {e}");
                Outcome::Continue(1)
            }
        };
    }

    // 2. In-process coreutils.
    if coreutils::is_builtin(program) {
        let mut stdin = streams.stdin.as_reader();
        let mut stdout = streams.stdout.as_writer();
        let mut stderr = streams.stderr.as_writer();
        let mut io_ctx = Io::new(&mut *stdin, &mut *stdout, &mut *stderr);
        let code = match coreutils::run_with(program, rest, &mut io_ctx) {
            Ok(code) => code,
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => 0,
            Err(e) => {
                let _ = writeln!(io_ctx.stderr, "rshell: {program}: {e}");
                1
            }
        };
        return Outcome::Continue(code);
    }

    // 3. External commands from $PATH.
    let mut err_fallback = streams.stderr.try_clone().ok();
    let mut command = Command::new(program);
    command.args(rest);
    state.apply_env(&mut command);
    command
        .stdin(streams.stdin.into_stdio())
        .stdout(streams.stdout.into_stdio())
        .stderr(streams.stderr.into_stdio());

    match command.status() {
        Ok(status) => {
            let code = status.code().unwrap_or_else(|| {
                #[cfg(unix)]
                {
                    use std::os::unix::process::ExitStatusExt;
                    status.signal().map_or(1, |sig| 128 + sig)
                }
                #[cfg(not(unix))]
                {
                    1
                }
            });
            Outcome::Continue(code)
        }
        Err(e) => {
            let (msg, code) = if e.kind() == io::ErrorKind::NotFound {
                (format!("rshell: {program}: command not found"), 127)
            } else {
                (format!("rshell: {program}: {e}"), 126)
            };
            if let Some(ref mut err_stream) = err_fallback {
                let _ = writeln!(err_stream.as_writer(), "{msg}");
            } else {
                eprintln!("{msg}");
            }
            Outcome::Continue(code)
        }
    }
}

fn apply_redirects(
    redirects: &[RedirectKind],
    state: &ShellState,
    streams: &mut StageStreams,
) -> io::Result<()> {
    for redir in redirects {
        match redir {
            RedirectKind::Stdin(word) => {
                let path = word.expand(state);
                let file = File::open(&path)
                    .map_err(|e| io::Error::new(e.kind(), format!("{path}: {e}")))?;
                streams.stdin = InputStream::File(file);
            }
            RedirectKind::StdoutTrunc(word) => {
                let path = word.expand(state);
                let file = File::create(&path)
                    .map_err(|e| io::Error::new(e.kind(), format!("{path}: {e}")))?;
                streams.stdout = OutputStream::File(file);
            }
            RedirectKind::StdoutAppend(word) => {
                let path = word.expand(state);
                let file = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)
                    .map_err(|e| io::Error::new(e.kind(), format!("{path}: {e}")))?;
                streams.stdout = OutputStream::File(file);
            }
            RedirectKind::StderrTrunc(word) => {
                let path = word.expand(state);
                let file = File::create(&path)
                    .map_err(|e| io::Error::new(e.kind(), format!("{path}: {e}")))?;
                streams.stderr = OutputStream::File(file);
            }
            RedirectKind::StderrAppend(word) => {
                let path = word.expand(state);
                let file = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)
                    .map_err(|e| io::Error::new(e.kind(), format!("{path}: {e}")))?;
                streams.stderr = OutputStream::File(file);
            }
            RedirectKind::StderrToStdout => {
                streams.stderr = streams.stdout.try_clone()?;
            }
        }
    }
    Ok(())
}
