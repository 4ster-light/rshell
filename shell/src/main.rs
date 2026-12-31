mod builtins;
mod editor;
mod executor;
mod parser;
mod state;

use builtins::Outcome;
use colored::Colorize;
use rustyline::error::ReadlineError;
use state::ShellState;
use std::env;
use std::fs::File;
use std::io::{self, BufRead, BufReader, IsTerminal};
use std::path::PathBuf;
use std::process;

const HISTORY_FILE: &str = ".rshell_history";

fn format_prompt(state: &ShellState) -> String {
    let current_dir = env::current_dir().unwrap_or_else(|_| PathBuf::from("?"));
    let home_dir = state.get_var("HOME").map(PathBuf::from);
    let user = state.get_var("USER").unwrap_or_else(|| "user".to_string());

    let display_dir = home_dir
        .as_deref()
        .and_then(|home| current_dir.strip_prefix(home).ok())
        .map(|p| {
            if p.as_os_str().is_empty() {
                "~".to_string()
            } else {
                format!("~/{}", p.to_string_lossy())
            }
        })
        .unwrap_or_else(|| current_dir.to_string_lossy().into_owned());

    format!("rshell @ {}:{}> ", user.yellow(), display_dir.blue())
        .bold()
        .green()
        .to_string()
}

fn history_path(state: &ShellState) -> Option<PathBuf> {
    state
        .get_var("HOME")
        .map(|home| PathBuf::from(home).join(HISTORY_FILE))
}

fn eval_line(line: &str, state: &mut ShellState) -> Outcome {
    match parser::parse_line(line) {
        Ok(Some(list)) => executor::execute_list(&list, state),
        Ok(None) => Outcome::Continue(state.last_status),
        Err(e) => {
            eprintln!("{}", format!("rshell: {e}").red());
            state.last_status = 2;
            Outcome::Continue(2)
        }
    }
}

fn run_interactive(state: &mut ShellState) -> i32 {
    // Catch SIGINT in the interactive shell so Ctrl+C interrupts foreground
    // children (whose signal disposition resets to SIG_DFL on exec) without
    // terminating rshell itself.
    let _ = ctrlc::set_handler(|| {});

    let hist_path = history_path(state);
    let mut rl = match editor::create_editor(hist_path.as_ref()) {
        Ok(ed) => ed,
        Err(e) => {
            eprintln!(
                "{}",
                format!(
                    "rshell: failed to initialize line editor ({e}); falling back to basic mode"
                )
                .yellow()
            );
            let stdin = io::stdin();
            return run_reader(stdin.lock(), state);
        }
    };

    let exit_code = loop {
        let prompt = format_prompt(state);
        match rl.readline(&prompt) {
            Ok(line) => {
                if !line.trim().is_empty() {
                    let _ = rl.add_history_entry(line.as_str());
                }
                if let Outcome::Exit(code) = eval_line(&line, state) {
                    break code;
                }
            }
            Err(ReadlineError::Interrupted) => {
                state.last_status = 130;
            }
            Err(ReadlineError::Eof) => {
                break state.last_status;
            }
            Err(e) => {
                eprintln!("{}", format!("Error reading input: {e}").red());
                break 1;
            }
        }
    };

    if let Some(path) = hist_path {
        let _ = rl.save_history(&path);
    }

    exit_code
}

fn run_reader<R: BufRead>(mut reader: R, state: &mut ShellState) -> i32 {
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => return state.last_status,
            Ok(_) => {
                if let Outcome::Exit(code) = eval_line(&line, state) {
                    return code;
                }
            }
            Err(e) => {
                eprintln!("{}", format!("Error reading input: {e}").red());
                return 1;
            }
        }
    }
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut state = ShellState::new();

    let exit_code = match args.as_slice() {
        [] => {
            if io::stdin().is_terminal() {
                run_interactive(&mut state)
            } else {
                let stdin = io::stdin();
                run_reader(stdin.lock(), &mut state)
            }
        }
        [flag, cmd] if flag == "-c" => match eval_line(cmd, &mut state) {
            Outcome::Continue(code) | Outcome::Exit(code) => code,
        },
        [flag] if flag == "-c" => {
            eprintln!("rshell: -c: option requires an argument");
            2
        }
        [script] => match File::open(script) {
            Ok(file) => run_reader(BufReader::new(file), &mut state),
            Err(e) => {
                eprintln!("rshell: {script}: {e}");
                127
            }
        },
        _ => {
            eprintln!("usage: rshell [-c command | script]");
            2
        }
    };

    process::exit(exit_code);
}
