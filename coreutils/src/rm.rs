use crate::Io;
use std::fs;
use std::io::{self, Result};
use std::path::Path;

/// Remove files or directories.
///
/// Supports `-r`/`-R` (recursive), `-f` (force / ignore missing files), and
/// `-d` (remove empty directories).
pub fn run(args: &[String], io: &mut Io<'_>) -> Result<i32> {
    let mut recursive = false;
    let mut force = false;
    let mut remove_empty_dirs = false;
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
                    'r' | 'R' => recursive = true,
                    'f' => force = true,
                    'd' => remove_empty_dirs = true,
                    other => {
                        writeln!(io.stderr, "rm: invalid option -- '{other}'")?;
                        return Ok(1);
                    }
                }
            }
            continue;
        }
        operands.push(arg.as_str());
    }

    if operands.is_empty() {
        if force {
            return Ok(0);
        }
        writeln!(io.stderr, "rm: missing operand")?;
        return Ok(1);
    }

    let mut status = 0;

    for target_str in operands {
        let path = Path::new(target_str);

        if is_protected_path(path) {
            writeln!(io.stderr, "rm: refusing to remove '{target_str}'")?;
            status = 1;
            continue;
        }

        let meta = match fs::symlink_metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::NotFound && force => continue,
            Err(e) => {
                writeln!(io.stderr, "rm: cannot remove '{target_str}': {e}")?;
                status = 1;
                continue;
            }
        };

        if meta.is_dir() {
            let res = if recursive {
                fs::remove_dir_all(path)
            } else if remove_empty_dirs {
                fs::remove_dir(path)
            } else {
                writeln!(
                    io.stderr,
                    "rm: cannot remove '{target_str}': Is a directory"
                )?;
                status = 1;
                continue;
            };
            if let Err(e) = res {
                writeln!(io.stderr, "rm: cannot remove '{target_str}': {e}")?;
                status = 1;
            }
        } else if let Err(e) = fs::remove_file(path) {
            writeln!(io.stderr, "rm: cannot remove '{target_str}': {e}")?;
            status = 1;
        }
    }

    Ok(status)
}

fn is_protected_path(path: &Path) -> bool {
    let trimmed = path.as_os_str();
    if trimmed == "/" || trimmed == "." || trimmed == ".." {
        return true;
    }
    matches!(
        path.components().next_back(),
        Some(
            std::path::Component::RootDir
                | std::path::Component::CurDir
                | std::path::Component::ParentDir
        )
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "rshell-rm-test-{}-{}-{label}",
            std::process::id(),
            id
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn run_rm(args: &[&str]) -> (i32, String) {
        let args: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        let mut stdin = io::empty();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut io_ctx = Io::new(&mut stdin, &mut stdout, &mut stderr);
        let code = run(&args, &mut io_ctx).unwrap();
        (code, String::from_utf8(stderr).unwrap())
    }

    #[test]
    fn removes_files_and_handles_force_flag() {
        let dir = temp_dir("files");
        let f = dir.join("gone.txt");
        fs::write(&f, "bye").unwrap();

        let (code, err) = run_rm(&[&f.to_string_lossy()]);
        assert_eq!(code, 0);
        assert!(err.is_empty());
        assert!(!f.exists());

        // Missing file fails without -f and succeeds with -f.
        let (code, err) = run_rm(&[&f.to_string_lossy()]);
        assert_eq!(code, 1);
        assert!(err.contains("cannot remove"));

        let (code, err) = run_rm(&["-f", &f.to_string_lossy()]);
        assert_eq!(code, 0);
        assert!(err.is_empty());

        let (code, _) = run_rm(&["-f"]);
        assert_eq!(code, 0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn requires_recursive_for_directories_and_protects_root() {
        let dir = temp_dir("dirs");
        let sub = dir.join("tree/leaf");
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join("data.txt"), "x").unwrap();
        let tree = dir.join("tree");

        let (code, err) = run_rm(&[&tree.to_string_lossy()]);
        assert_eq!(code, 1);
        assert!(err.contains("Is a directory"));

        let (code, err) = run_rm(&["-rf", &tree.to_string_lossy()]);
        assert_eq!(code, 0);
        assert!(err.is_empty());
        assert!(!tree.exists());

        let (code, err) = run_rm(&["-rf", "/"]);
        assert_eq!(code, 1);
        assert!(err.contains("refusing to remove"));

        let _ = fs::remove_dir_all(&dir);
    }
}
