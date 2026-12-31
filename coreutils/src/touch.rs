use crate::Io;
use std::fs::OpenOptions;
use std::io::Result;
use std::path::Path;
use std::time::SystemTime;

/// Create empty files or update their modification timestamps.
///
/// Supports `-c` to avoid creating files that do not already exist.
pub fn run(args: &[String], io: &mut Io<'_>) -> Result<i32> {
    let mut no_create = false;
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
                    'c' => no_create = true,
                    other => {
                        writeln!(io.stderr, "touch: invalid option -- '{other}'")?;
                        return Ok(1);
                    }
                }
            }
            continue;
        }
        operands.push(arg.as_str());
    }

    if operands.is_empty() {
        writeln!(io.stderr, "touch: missing file operand")?;
        return Ok(1);
    }

    let mut status = 0;

    for target_str in operands {
        let path = Path::new(target_str);
        if path.exists() {
            let res = OpenOptions::new()
                .write(true)
                .open(path)
                .and_then(|file| file.set_modified(SystemTime::now()));
            if let Err(e) = res {
                writeln!(io.stderr, "touch: cannot touch '{target_str}': {e}")?;
                status = 1;
            }
        } else if !no_create
            && let Err(e) = OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(path)
        {
            writeln!(io.stderr, "touch: cannot touch '{target_str}': {e}")?;
            status = 1;
        }
    }

    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "rshell-touch-test-{}-{}-{label}",
            std::process::id(),
            id
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn run_touch(args: &[&str]) -> (i32, String) {
        let args: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        let mut stdin = io::empty();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut io_ctx = Io::new(&mut stdin, &mut stdout, &mut stderr);
        let code = run(&args, &mut io_ctx).unwrap();
        (code, String::from_utf8(stderr).unwrap())
    }

    #[test]
    fn creates_file_and_respects_no_create() {
        let dir = temp_dir("basic");
        let missing = dir.join("nope.txt");
        let created = dir.join("new.txt");

        let (code, err) = run_touch(&["-c", &missing.to_string_lossy()]);
        assert_eq!(code, 0);
        assert!(err.is_empty());
        assert!(!missing.exists());

        let (code, err) = run_touch(&[&created.to_string_lossy()]);
        assert_eq!(code, 0);
        assert!(err.is_empty());
        assert!(created.is_file());

        // Touching existing file preserves its contents.
        fs::write(&created, "keep me").unwrap();
        let (code, err) = run_touch(&[&created.to_string_lossy()]);
        assert_eq!(code, 0);
        assert!(err.is_empty());
        assert_eq!(fs::read_to_string(&created).unwrap(), "keep me");

        let _ = fs::remove_dir_all(&dir);
    }
}
