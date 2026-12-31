use crate::Io;
use std::fs;
use std::io::{self, Result};
use std::path::{Path, PathBuf};

/// Move (rename) files and directories.
///
/// Usage:
/// - `mv [-f|-n] <source> <dest>`
/// - `mv [-f|-n] <source...> <directory>`
pub fn run(args: &[String], io: &mut Io<'_>) -> Result<i32> {
    let mut no_clobber = false;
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
                    'f' => no_clobber = false,
                    'n' => no_clobber = true,
                    other => {
                        writeln!(io.stderr, "mv: invalid option -- '{other}'")?;
                        return Ok(1);
                    }
                }
            }
            continue;
        }
        operands.push(arg.as_str());
    }

    match operands.as_slice() {
        [] => {
            writeln!(io.stderr, "mv: missing file operand")?;
            return Ok(1);
        }
        [only] => {
            writeln!(
                io.stderr,
                "mv: missing destination file operand after '{only}'"
            )?;
            return Ok(1);
        }
        _ => {}
    }

    let (sources, dest_slice) = operands.split_at(operands.len() - 1);
    let dest = Path::new(dest_slice[0]);
    let dest_is_dir = dest.is_dir();

    if sources.len() > 1 && !dest_is_dir {
        writeln!(
            io.stderr,
            "mv: target '{}' is not a directory",
            dest.display()
        )?;
        return Ok(1);
    }

    let mut status = 0;

    for src_str in sources {
        let src = Path::new(src_str);
        let meta = match fs::symlink_metadata(src) {
            Ok(m) => m,
            Err(e) => {
                writeln!(io.stderr, "mv: cannot stat '{src_str}': {e}")?;
                status = 1;
                continue;
            }
        };

        let target: PathBuf = if dest_is_dir {
            match src.file_name() {
                Some(name) => dest.join(name),
                None => {
                    writeln!(io.stderr, "mv: cannot determine file name for '{src_str}'")?;
                    status = 1;
                    continue;
                }
            }
        } else {
            dest.to_path_buf()
        };

        if same_existing_path(src, &target) {
            writeln!(
                io.stderr,
                "mv: '{src_str}' and '{}' are the same file",
                target.display()
            )?;
            status = 1;
            continue;
        }

        if no_clobber && target.exists() {
            continue;
        }

        if let Err(e) = move_path(src, &target, meta.is_dir()) {
            writeln!(
                io.stderr,
                "mv: cannot move '{src_str}' to '{}': {e}",
                target.display()
            )?;
            status = 1;
        }
    }

    Ok(status)
}

fn move_path(src: &Path, dst: &Path, is_dir: bool) -> Result<()> {
    match fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {
            if is_dir {
                copy_dir_recursive(src, dst)?;
                fs::remove_dir_all(src)?;
            } else {
                fs::copy(src, dst)?;
                fs::remove_file(src)?;
            }
            Ok(())
        }
        Err(e) => Err(e),
    }
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_recursive(&src_path, &dst_path)?;
        } else {
            fs::copy(&src_path, &dst_path)?;
        }
    }
    Ok(())
}

fn same_existing_path(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "rshell-mv-test-{}-{}-{label}",
            std::process::id(),
            id
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn run_mv(args: &[&str]) -> (i32, String) {
        let args: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        let mut stdin = io::empty();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut io_ctx = Io::new(&mut stdin, &mut stdout, &mut stderr);
        let code = run(&args, &mut io_ctx).unwrap();
        (code, String::from_utf8(stderr).unwrap())
    }

    #[test]
    fn renames_file_and_moves_multiple_into_directory() {
        let dir = temp_dir("basic");
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        let dest = dir.join("dest");
        fs::write(&a, "one").unwrap();
        fs::create_dir(&dest).unwrap();

        let (code, err) = run_mv(&[&a.to_string_lossy(), &b.to_string_lossy()]);
        assert_eq!(code, 0);
        assert!(err.is_empty());
        assert!(!a.exists());
        assert_eq!(fs::read_to_string(&b).unwrap(), "one");

        let c = dir.join("c.txt");
        fs::write(&c, "two").unwrap();
        let (code, err) = run_mv(&[
            &b.to_string_lossy(),
            &c.to_string_lossy(),
            &dest.to_string_lossy(),
        ]);
        assert_eq!(code, 0);
        assert!(err.is_empty());
        assert_eq!(fs::read_to_string(dest.join("b.txt")).unwrap(), "one");
        assert_eq!(fs::read_to_string(dest.join("c.txt")).unwrap(), "two");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn respects_no_clobber_flag() {
        let dir = temp_dir("noclobber");
        let src = dir.join("src.txt");
        let dst = dir.join("dst.txt");
        fs::write(&src, "new").unwrap();
        fs::write(&dst, "keep").unwrap();

        let (code, err) = run_mv(&["-n", &src.to_string_lossy(), &dst.to_string_lossy()]);
        assert_eq!(code, 0);
        assert!(err.is_empty());
        assert!(src.exists());
        assert_eq!(fs::read_to_string(&dst).unwrap(), "keep");

        let _ = fs::remove_dir_all(&dir);
    }
}
