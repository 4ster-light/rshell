use crate::Io;
use std::env;
use std::io::Result;

/// Print the current working directory.
pub fn run(_args: &[String], io: &mut Io<'_>) -> Result<i32> {
    let dir = env::current_dir()?;
    writeln!(io.stdout, "{}", dir.display())?;
    io.stdout.flush()?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    #[test]
    fn prints_current_working_directory() {
        let expected = format!("{}\n", env::current_dir().unwrap().display());
        let mut stdin = io::empty();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut io_ctx = Io::new(&mut stdin, &mut stdout, &mut stderr);

        let code = run(&[], &mut io_ctx).unwrap();
        assert_eq!(code, 0);
        assert_eq!(String::from_utf8(stdout).unwrap(), expected);
        assert!(stderr.is_empty());
    }
}
