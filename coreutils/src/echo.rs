use crate::Io;
use std::io::Result;

/// Print arguments separated by spaces.
///
/// Supports `-n` to omit the trailing newline.
pub fn run(args: &[String], io: &mut Io<'_>) -> Result<i32> {
    let mut newline = true;
    let mut print_args = args;

    if let Some(first) = args.first()
        && first == "-n"
    {
        newline = false;
        print_args = &args[1..];
    }

    write!(io.stdout, "{}", print_args.join(" "))?;
    if newline {
        writeln!(io.stdout)?;
    }
    io.stdout.flush()?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    fn run_echo(args: &[&str]) -> (i32, String, String) {
        let args: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        let mut stdin = io::empty();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut io_ctx = Io::new(&mut stdin, &mut stdout, &mut stderr);
        let code = run(&args, &mut io_ctx).unwrap();
        (
            code,
            String::from_utf8(stdout).unwrap(),
            String::from_utf8(stderr).unwrap(),
        )
    }

    #[test]
    fn joins_arguments_with_trailing_newline() {
        let (code, out, err) = run_echo(&["hello", "world"]);
        assert_eq!(code, 0);
        assert_eq!(out, "hello world\n");
        assert!(err.is_empty());
    }

    #[test]
    fn omits_newline_with_dash_n() {
        let (code, out, err) = run_echo(&["-n", "hello", "world"]);
        assert_eq!(code, 0);
        assert_eq!(out, "hello world");
        assert!(err.is_empty());
    }

    #[test]
    fn empty_args_prints_blank_line() {
        let (code, out, err) = run_echo(&[]);
        assert_eq!(code, 0);
        assert_eq!(out, "\n");
        assert!(err.is_empty());
    }
}
