use crate::Io;
use std::fs;
use std::io::Result;

/// Create directories.
///
/// Supports `-p` to create parent directories as needed and succeed if the
/// directory already exists.
pub fn run(args: &[String], io: &mut Io<'_>) -> Result<i32> {
    let mut parents = false;
    let mut operands: Vec<&str> = Vec::new();
    let mut parsing_flags = true;

    for arg in args {
        if parsing_flags && arg == "--" {
            parsing_flags = false;
            continue;
        }
        if parsing_flags && arg.starts_with('-') && arg.len() > 1 {
            for ch in arg[1..].chars() {
                match ch {
                    'p' => parents = true,
                    other => {
                        writeln!(io.stderr, "mkdir: invalid option -- '{other}'")?;
                        return Ok(1);
                    }
                }
            }
            continue;
        }
        operands.push(arg.as_str());
    }

    if operands.is_empty() {
        writeln!(io.stderr, "mkdir: missing operand")?;
        return Ok(1);
    }

    let mut status = 0;
    for dir in operands {
        let res = if parents {
            fs::create_dir_all(dir)
        } else {
            fs::create_dir(dir)
        };
        if let Err(e) = res {
            writeln!(io.stderr, "mkdir: cannot create directory '{dir}': {e}")?;
            status = 1;
        }
    }

    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "rshell-mkdir-test-{}-{}-{label}",
            std::process::id(),
            id
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn run_mkdir(args: &[&str]) -> (i32, String) {
        let args: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        let mut stdin = io::empty();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut io_ctx = Io::new(&mut stdin, &mut stdout, &mut stderr);
        let code = run(&args, &mut io_ctx).unwrap();
        (code, String::from_utf8(stderr).unwrap())
    }

    #[test]
    fn creates_single_and_nested_directories() {
        let dir = temp_dir("nested");
        let child = dir.join("one");
        let nested = dir.join("a/b/c");

        let (code, err) = run_mkdir(&[&child.to_string_lossy()]);
        assert_eq!(code, 0);
        assert!(err.is_empty());
        assert!(child.is_dir());

        // Without -p, creating nested missing parents fails.
        let (code, err) = run_mkdir(&[&nested.to_string_lossy()]);
        assert_eq!(code, 1);
        assert!(err.contains("cannot create directory"));

        // With -p, nested creation and repeated calls succeed.
        let (code, err) = run_mkdir(&["-p", &nested.to_string_lossy()]);
        assert_eq!(code, 0);
        assert!(err.is_empty());
        assert!(nested.is_dir());

        let (code, _) = run_mkdir(&["-p", &nested.to_string_lossy()]);
        assert_eq!(code, 0);

        let _ = fs::remove_dir_all(&dir);
    }
}
