//! Interactive line editing, persistent history, and tab completion powered by `rustyline`.

use crate::builtins;
use colored::Colorize;
use rustyline::completion::{Completer, FilenameCompleter, Pair};
use rustyline::error::ReadlineError;
use rustyline::highlight::{CmdKind, Highlighter};
use rustyline::hint::{Hinter, HistoryHinter};
use rustyline::history::DefaultHistory;
use rustyline::validate::Validator;
use rustyline::{Config, Context, Editor, Helper};
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::PathBuf;

/// Line-editor helper combining command/file tab completion and history hints.
pub struct ShellHelper {
    file_completer: FilenameCompleter,
    hinter: HistoryHinter,
}

impl Default for ShellHelper {
    fn default() -> Self {
        Self::new()
    }
}

impl ShellHelper {
    pub fn new() -> Self {
        Self {
            file_completer: FilenameCompleter::new(),
            hinter: HistoryHinter::new(),
        }
    }
}

impl Helper for ShellHelper {}
impl Validator for ShellHelper {}

impl Hinter for ShellHelper {
    type Hint = String;

    fn hint(&self, line: &str, pos: usize, ctx: &Context<'_>) -> Option<Self::Hint> {
        self.hinter.hint(line, pos, ctx)
    }
}

impl Highlighter for ShellHelper {
    fn highlight_hint<'h>(&self, hint: &'h str) -> Cow<'h, str> {
        Cow::Owned(hint.bright_black().to_string())
    }

    fn highlight_char(&self, _line: &str, _pos: usize, _kind: CmdKind) -> bool {
        false
    }
}

impl Completer for ShellHelper {
    type Candidate = Pair;

    fn complete(
        &self,
        line: &str,
        pos: usize,
        ctx: &Context<'_>,
    ) -> rustyline::Result<(usize, Vec<Pair>)> {
        let slice = &line[..pos];
        let token_start = find_token_start(slice);
        let prefix = &slice[token_start..];
        let before_token = slice[..token_start].trim_end();

        let in_command_pos = before_token.is_empty()
            || before_token.ends_with('|')
            || before_token.ends_with(';')
            || before_token.ends_with("&&")
            || before_token.ends_with("||");

        if in_command_pos && !prefix.contains('/') && !prefix.starts_with('.') {
            let candidates = complete_commands(prefix);
            if !candidates.is_empty() {
                return Ok((token_start, candidates));
            }
        }

        self.file_completer.complete(line, pos, ctx)
    }
}

fn find_token_start(slice: &str) -> usize {
    slice
        .rfind(|c: char| c.is_whitespace() || matches!(c, '|' | ';' | '&' | '<' | '>'))
        .map_or(0, |idx| idx + 1)
}

fn complete_commands(prefix: &str) -> Vec<Pair> {
    let mut names = BTreeSet::new();

    for &name in builtins::BUILTINS {
        if name.starts_with(prefix) {
            names.insert(name.to_string());
        }
    }

    for &name in coreutils::BUILTINS {
        if name.starts_with(prefix) {
            names.insert(name.to_string());
        }
    }

    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            let Ok(entries) = fs::read_dir(dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.starts_with(prefix) {
                    continue;
                }
                if is_executable(&entry.path()) {
                    names.insert(name);
                }
            }
        }
    }

    names
        .into_iter()
        .map(|name| Pair {
            display: name.clone(),
            replacement: name,
        })
        .collect()
}

fn is_executable(path: &std::path::Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Create a configured interactive [`Editor`] with completion, history hints,
/// and loaded history from `history_path`.
pub fn create_editor(
    history_path: Option<&PathBuf>,
) -> Result<Editor<ShellHelper, DefaultHistory>, ReadlineError> {
    let config = Config::builder()
        .auto_add_history(false)
        .max_history_size(5_000)?
        .build();
    let mut editor = Editor::with_config(config)?;
    editor.set_helper(Some(ShellHelper::new()));
    if let Some(path) = history_path {
        let _ = editor.load_history(path);
    }
    Ok(editor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completes_builtins_and_coreutils_at_command_position() {
        let matches = complete_commands("ex");
        assert!(matches.iter().any(|p| p.replacement == "exit"));
        assert!(matches.iter().any(|p| p.replacement == "export"));

        let matches = complete_commands("mk");
        assert!(matches.iter().any(|p| p.replacement == "mkdir"));
    }

    #[test]
    fn finds_token_start_after_operators_and_spaces() {
        assert_eq!(find_token_start("ec"), 0);
        assert_eq!(find_token_start("echo hi | ca"), 10);
        assert_eq!(find_token_start("ls -la && mk"), 10);
    }
}
