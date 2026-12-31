//! Shell lexer, parser, and word expansion.
//!
//! Supports:
//! - Single quotes `'...'` (literal) and double quotes `"..."` (variable expansion)
//! - Backslash escapes `\`
//! - `#` comments at the start of unquoted tokens
//! - Tilde (`~`, `~/...`) and variable (`$VAR`, `${VAR}`, `$?`) expansion at execution time
//! - Pipes (`|`), lists (`;`, `&&`, `||`), and redirections (`<`, `>`, `>>`, `2>`, `2>>`, `2>&1`)

use crate::state::ShellState;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError(pub String);

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "syntax error: {}", self.0)
    }
}

impl std::error::Error for ParseError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WordPart {
    Unquoted(String),
    SingleQuoted(String),
    DoubleQuoted(Vec<DqPart>),
    Var(String),
    LastStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DqPart {
    Literal(String),
    Var(String),
    LastStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    pub parts: Vec<WordPart>,
}

impl Word {
    /// Expand tilde prefixes and variables against the current [`ShellState`].
    pub fn expand(&self, state: &ShellState) -> String {
        let mut out = String::new();
        for (idx, part) in self.parts.iter().enumerate() {
            match part {
                WordPart::Unquoted(s) => {
                    if idx == 0
                        && (s == "~" || s.starts_with("~/"))
                        && let Some(home) = state.get_var("HOME")
                    {
                        out.push_str(&home);
                        out.push_str(&s[1..]);
                        continue;
                    }
                    out.push_str(s);
                }
                WordPart::SingleQuoted(s) => out.push_str(s),
                WordPart::DoubleQuoted(dq_parts) => {
                    for dq in dq_parts {
                        match dq {
                            DqPart::Literal(s) => out.push_str(s),
                            DqPart::Var(name) => {
                                if let Some(val) = state.get_var(name) {
                                    out.push_str(&val);
                                }
                            }
                            DqPart::LastStatus => out.push_str(&state.last_status.to_string()),
                        }
                    }
                }
                WordPart::Var(name) => {
                    if let Some(val) = state.get_var(name) {
                        out.push_str(&val);
                    }
                }
                WordPart::LastStatus => out.push_str(&state.last_status.to_string()),
            }
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RedirectKind {
    Stdin(Word),
    StdoutTrunc(Word),
    StdoutAppend(Word),
    StderrTrunc(Word),
    StderrAppend(Word),
    StderrToStdout,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimpleCommand {
    pub args: Vec<Word>,
    pub redirects: Vec<RedirectKind>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pipeline {
    pub commands: Vec<SimpleCommand>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListOp {
    Seq,
    And,
    Or,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandList {
    pub first: Pipeline,
    pub rest: Vec<(ListOp, Pipeline)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Word(Word),
    Pipe,
    And,
    Or,
    Semi,
    RedirIn,
    RedirOut,
    RedirAppend,
    RedirErrOut,
    RedirErrAppend,
    RedirErrToOut,
}

/// Parse a single shell input line into a [`CommandList`].
///
/// Returns `Ok(None)` for empty or comment-only lines.
pub fn parse_line(input: &str) -> Result<Option<CommandList>, ParseError> {
    let tokens = tokenize(input)?;
    if tokens.is_empty() {
        return Ok(None);
    }

    let mut pos = 0;
    let first = parse_pipeline(&tokens, &mut pos)?;
    let mut rest = Vec::new();

    while pos < tokens.len() {
        let op = match tokens[pos] {
            Token::Semi => ListOp::Seq,
            Token::And => ListOp::And,
            Token::Or => ListOp::Or,
            _ => {
                return Err(ParseError(format!("unexpected token: {:?}", tokens[pos])));
            }
        };
        pos += 1;

        // Allow trailing `;` at end of line.
        if op == ListOp::Seq && pos == tokens.len() {
            break;
        }
        if pos == tokens.len() {
            return Err(ParseError("expected command after operator".to_string()));
        }

        let next = parse_pipeline(&tokens, &mut pos)?;
        rest.push((op, next));
    }

    Ok(Some(CommandList { first, rest }))
}

fn parse_pipeline(tokens: &[Token], pos: &mut usize) -> Result<Pipeline, ParseError> {
    let mut commands = vec![parse_simple_command(tokens, pos)?];

    while *pos < tokens.len() && tokens[*pos] == Token::Pipe {
        *pos += 1;
        if *pos == tokens.len() {
            return Err(ParseError("expected command after '|'".to_string()));
        }
        commands.push(parse_simple_command(tokens, pos)?);
    }

    Ok(Pipeline { commands })
}

fn parse_simple_command(tokens: &[Token], pos: &mut usize) -> Result<SimpleCommand, ParseError> {
    let mut args = Vec::new();
    let mut redirects = Vec::new();

    while *pos < tokens.len() {
        match &tokens[*pos] {
            Token::Word(w) => {
                args.push(w.clone());
                *pos += 1;
            }
            Token::RedirErrToOut => {
                redirects.push(RedirectKind::StderrToStdout);
                *pos += 1;
            }
            Token::RedirIn
            | Token::RedirOut
            | Token::RedirAppend
            | Token::RedirErrOut
            | Token::RedirErrAppend => {
                let kind_tok = tokens[*pos].clone();
                *pos += 1;
                let Some(Token::Word(target)) = tokens.get(*pos) else {
                    return Err(ParseError(
                        "expected file target after redirection".to_string(),
                    ));
                };
                let target = target.clone();
                *pos += 1;
                let redir = match kind_tok {
                    Token::RedirIn => RedirectKind::Stdin(target),
                    Token::RedirOut => RedirectKind::StdoutTrunc(target),
                    Token::RedirAppend => RedirectKind::StdoutAppend(target),
                    Token::RedirErrOut => RedirectKind::StderrTrunc(target),
                    Token::RedirErrAppend => RedirectKind::StderrAppend(target),
                    _ => unreachable!(),
                };
                redirects.push(redir);
            }
            Token::Pipe | Token::And | Token::Or | Token::Semi => break,
        }
    }

    if args.is_empty() && redirects.is_empty() {
        return Err(ParseError("expected command".to_string()));
    }

    Ok(SimpleCommand { args, redirects })
}

fn tokenize(input: &str) -> Result<Vec<Token>, ParseError> {
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    let mut tokens = Vec::new();

    while i < chars.len() {
        // Skip whitespace.
        if chars[i].is_whitespace() {
            i += 1;
            continue;
        }

        // Unquoted comment starts at token boundary.
        if chars[i] == '#' {
            break;
        }

        // Operators and redirections.
        match chars[i] {
            ';' => {
                tokens.push(Token::Semi);
                i += 1;
                continue;
            }
            '|' => {
                if i + 1 < chars.len() && chars[i + 1] == '|' {
                    tokens.push(Token::Or);
                    i += 2;
                } else {
                    tokens.push(Token::Pipe);
                    i += 1;
                }
                continue;
            }
            '&' => {
                if i + 1 < chars.len() && chars[i + 1] == '&' {
                    tokens.push(Token::And);
                    i += 2;
                    continue;
                }
                return Err(ParseError(
                    "unexpected '&' (background jobs not supported yet)".to_string(),
                ));
            }
            '<' => {
                tokens.push(Token::RedirIn);
                i += 1;
                continue;
            }
            '>' => {
                if i + 1 < chars.len() && chars[i + 1] == '>' {
                    tokens.push(Token::RedirAppend);
                    i += 2;
                } else {
                    tokens.push(Token::RedirOut);
                    i += 1;
                }
                continue;
            }
            '2' if i + 1 < chars.len() && chars[i + 1] == '>' => {
                if i + 3 < chars.len() && chars[i + 2] == '&' && chars[i + 3] == '1' {
                    tokens.push(Token::RedirErrToOut);
                    i += 4;
                } else if i + 2 < chars.len() && chars[i + 2] == '>' {
                    tokens.push(Token::RedirErrAppend);
                    i += 3;
                } else {
                    tokens.push(Token::RedirErrOut);
                    i += 2;
                }
                continue;
            }
            _ => {}
        }

        // Otherwise, scan a word (may combine adjacent unquoted/quoted/var parts).
        let word = scan_word(&chars, &mut i)?;
        tokens.push(Token::Word(word));
    }

    Ok(tokens)
}

fn is_word_terminator(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '|' | '&' | ';' | '<' | '>')
}

fn scan_word(chars: &[char], i: &mut usize) -> Result<Word, ParseError> {
    let mut parts: Vec<WordPart> = Vec::new();
    let mut buf = String::new();

    let flush_unquoted = |buf: &mut String, parts: &mut Vec<WordPart>| {
        if !buf.is_empty() {
            parts.push(WordPart::Unquoted(std::mem::take(buf)));
        }
    };

    while *i < chars.len() && !is_word_terminator(chars[*i]) {
        match chars[*i] {
            '\'' => {
                flush_unquoted(&mut buf, &mut parts);
                *i += 1;
                let mut content = String::new();
                let mut closed = false;
                while *i < chars.len() {
                    if chars[*i] == '\'' {
                        *i += 1;
                        closed = true;
                        break;
                    }
                    content.push(chars[*i]);
                    *i += 1;
                }
                if !closed {
                    return Err(ParseError("unterminated single quote".to_string()));
                }
                parts.push(WordPart::SingleQuoted(content));
            }
            '"' => {
                flush_unquoted(&mut buf, &mut parts);
                *i += 1;
                let dq = scan_double_quoted(chars, i)?;
                parts.push(WordPart::DoubleQuoted(dq));
            }
            '\\' => {
                *i += 1;
                if *i >= chars.len() {
                    return Err(ParseError("trailing backslash".to_string()));
                }
                buf.push(chars[*i]);
                *i += 1;
            }
            '$' => {
                if let Some(var_part) = try_scan_var(chars, i)? {
                    flush_unquoted(&mut buf, &mut parts);
                    parts.push(var_part);
                } else {
                    buf.push('$');
                    *i += 1;
                }
            }
            ch => {
                buf.push(ch);
                *i += 1;
            }
        }
    }

    flush_unquoted(&mut buf, &mut parts);
    Ok(Word { parts })
}

fn scan_double_quoted(chars: &[char], i: &mut usize) -> Result<Vec<DqPart>, ParseError> {
    let mut dq_parts = Vec::new();
    let mut buf = String::new();

    let flush = |buf: &mut String, dq_parts: &mut Vec<DqPart>| {
        if !buf.is_empty() {
            dq_parts.push(DqPart::Literal(std::mem::take(buf)));
        }
    };

    while *i < chars.len() {
        match chars[*i] {
            '"' => {
                *i += 1;
                flush(&mut buf, &mut dq_parts);
                return Ok(dq_parts);
            }
            '\\' => {
                if *i + 1 < chars.len() {
                    let next = chars[*i + 1];
                    if matches!(next, '"' | '\\' | '$' | '`') {
                        buf.push(next);
                        *i += 2;
                        continue;
                    }
                }
                buf.push('\\');
                *i += 1;
            }
            '$' => {
                if let Some(var_part) = try_scan_var(chars, i)? {
                    flush(&mut buf, &mut dq_parts);
                    match var_part {
                        WordPart::Var(name) => dq_parts.push(DqPart::Var(name)),
                        WordPart::LastStatus => dq_parts.push(DqPart::LastStatus),
                        _ => unreachable!(),
                    }
                } else {
                    buf.push('$');
                    *i += 1;
                }
            }
            ch => {
                buf.push(ch);
                *i += 1;
            }
        }
    }

    Err(ParseError("unterminated double quote".to_string()))
}

fn try_scan_var(chars: &[char], i: &mut usize) -> Result<Option<WordPart>, ParseError> {
    debug_assert_eq!(chars[*i], '$');
    if *i + 1 >= chars.len() {
        return Ok(None);
    }

    let next = chars[*i + 1];
    if next == '?' {
        *i += 2;
        return Ok(Some(WordPart::LastStatus));
    }

    if next == '{' {
        let mut j = *i + 2;
        let mut name = String::new();
        while j < chars.len() && chars[j] != '}' {
            name.push(chars[j]);
            j += 1;
        }
        if j >= chars.len() {
            return Err(ParseError("unterminated '${...}'".to_string()));
        }
        if name == "?" {
            *i = j + 1;
            return Ok(Some(WordPart::LastStatus));
        }
        if !is_valid_var_name(&name) {
            return Err(ParseError(format!("invalid variable name '${{{name}}}'")));
        }
        *i = j + 1;
        return Ok(Some(WordPart::Var(name)));
    }

    if is_var_start(next) {
        let mut j = *i + 1;
        let mut name = String::new();
        while j < chars.len() && is_var_continue(chars[j]) {
            name.push(chars[j]);
            j += 1;
        }
        *i = j;
        return Ok(Some(WordPart::Var(name)));
    }

    Ok(None)
}

pub fn is_valid_var_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    is_var_start(first) && chars.all(is_var_continue)
}

fn is_var_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_var_continue(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expand_args(cmd: &SimpleCommand, state: &ShellState) -> Vec<String> {
        cmd.args.iter().map(|w| w.expand(state)).collect()
    }

    #[test]
    fn parses_quotes_and_escapes() {
        let mut state = ShellState::new();
        state.set_var("GREETING".to_string(), "hi there".to_string());
        state.last_status = 42;

        let list = parse_line(r#"echo "hello $GREETING" '$GREETING' two\ words $? "" # ignored"#)
            .unwrap()
            .unwrap();
        let args = expand_args(&list.first.commands[0], &state);
        assert_eq!(
            args,
            vec!["echo", "hello hi there", "$GREETING", "two words", "42", ""]
        );
    }

    #[test]
    fn expands_tilde_only_when_unquoted() {
        let mut state = ShellState::new();
        state.set_var("HOME".to_string(), "/home/test".to_string());

        let list = parse_line(r#"echo ~ ~/dev "~" '~/dev'"#).unwrap().unwrap();
        let args = expand_args(&list.first.commands[0], &state);
        assert_eq!(
            args,
            vec!["echo", "/home/test", "/home/test/dev", "~", "~/dev"]
        );
    }

    #[test]
    fn parses_pipelines_lists_and_redirections() {
        let list =
            parse_line("cat < in.txt | echo ok > out.txt 2>&1 && pwd >> log.txt || echo fail;")
                .unwrap()
                .unwrap();
        assert_eq!(list.first.commands.len(), 2);
        assert_eq!(list.first.commands[0].redirects.len(), 1);
        assert_eq!(list.first.commands[1].redirects.len(), 2);
        assert_eq!(list.rest.len(), 2);
        assert_eq!(list.rest[0].0, ListOp::And);
        assert_eq!(list.rest[1].0, ListOp::Or);
    }

    #[test]
    fn rejects_invalid_syntax() {
        assert!(parse_line("echo 'unterminated").is_err());
        assert!(parse_line("echo \"unterminated").is_err());
        assert!(parse_line("| cat").is_err());
        assert!(parse_line("echo hi |").is_err());
        assert!(parse_line("echo hi >").is_err());
        assert!(parse_line("echo ${BAD-NAME}").is_err());
    }

    #[test]
    fn empty_and_comment_lines_return_none() {
        assert_eq!(parse_line("   ").unwrap(), None);
        assert_eq!(parse_line("  # just a comment").unwrap(), None);
    }
}
