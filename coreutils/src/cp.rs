use crate::Io;
use std::fs;
use std::io::Result;
use std::path::{Path, PathBuf};

/// Copy files and directories.
///
/// Usage:
/// - `cp [-r|-R] <source> <dest>`
/// - `cp [-r|-R] <source...> <directory>`
pub fn run(args: &[String], io: &mut Io<'_>) -> Result<i32> {
    let mut recursive = false;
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
                    other => {
                        writeln!(io.stderr, "cp: invalid option -- '{other}'")?;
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
            writeln!(io.stderr, "cp: missing file operand")?;
            return Ok(1);
        }
        [only] => {
            writeln!(
                io.stderr,
                "cp: missing destination file operand after '{only}'"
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
            "cp: target '{}' is not a directory",
            dest.display()
        )?;
        return Ok(1);
    }

    let mut status = 0;

    for src_str in sources {
        let src = Path::new(src_str);
        let meta = match fs::metadata(src) {
            Ok(m) => m,
            Err(e) => {
                writeln!(io.stderr, "cp: cannot stat '{src_str}': {e}")?;
                status = 1;
                continue;
            }
        };

        let target: PathBuf = if dest_is_dir {
            match src.file_name() {
                Some(name) => dest.join(name),
                None => {
                    writeln!(io.stderr, "cp: cannot determine file name for '{src_str}'")?;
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
                "cp: '{src_str}' and '{}' are the same file",
                target.display()
            )?;
            status = 1;
            continue;
        }

        if meta.is_dir() {
            if !recursive {
                writeln!(
                    io.stderr,
                    "cp: -r not specified; omitting directory '{src_str}'"
                )?;
                status = 1;
                continue;
            }

            if is_copy_into_self(src, &target) {
                writeln!(
                    io.stderr,
                    "cp: cannot copy a directory, '{src_str}', into itself, '{}'",
                    target.display()
                )?;
                status = 1;
                continue;
            }

            if let Err(e) = copy_dir_recursive(src, &target) {
                writeln!(
                    io.stderr,
                    "cp: cannot copy directory '{src_str}' to '{}': {e}",
                    target.display()
                )?;
                status = 1;
            }
        } else if let Err(e) = fs::copy(src, &target) {
            writeln!(
                io.stderr,
                "cp: cannot copy '{src_str}' to '{}': {e}",
                target.display()
            )?;
            status = 1;
        }
    }

    Ok(status)
}

fn same_existing_path(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

fn is_copy_into_self(src: &Path, target: &Path) -> bool {
    let Ok(src_canon) = fs::canonicalize(src) else {
        return false;
    };
    let mut probe = Some(target);
    while let Some(p) = probe {
        if let Ok(canon) = fs::canonicalize(p) {
            return canon == src_canon || canon.starts_with(&src_canon);
        }
        probe = p.parent();
    }
    false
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "rshell-cp-test-{}-{}-{label}",
            std::process::id(),
            id
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn run_cp(args: &[&str]) -> (i32, String, String) {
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
    fn rejects_missing_operands() {
        let (code, _, err) = run_cp(&[]);
        assert_eq!(code, 1);
        assert!(err.contains("missing file operand"));

        let (code, _, err) = run_cp(&["only.txt"]);
        assert_eq!(code, 1);
        assert!(err.contains("missing destination file operand"));
    }

    #[test]
    fn copies_single_file() {
        let dir = temp_dir("single");
        let src = dir.join("src.txt");
        let dst = dir.join("dst.txt");
        fs::write(&src, "hello cp").unwrap();

        let (code, _, err) = run_cp(&[&src.to_string_lossy(), &dst.to_string_lossy()]);
        assert_eq!(code, 0);
        assert!(err.is_empty());
        assert_eq!(fs::read_to_string(&dst).unwrap(), "hello cp");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn copies_multiple_files_into_directory() {
        let dir = temp_dir("multi");
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        let target_dir = dir.join("out");
        fs::write(&a, "A").unwrap();
        fs::write(&b, "B").unwrap();
        fs::create_dir(&target_dir).unwrap();

        let (code, _, err) = run_cp(&[
            &a.to_string_lossy(),
            &b.to_string_lossy(),
            &target_dir.to_string_lossy(),
        ]);
        assert_eq!(code, 0);
        assert!(err.is_empty());
        assert_eq!(fs::read_to_string(target_dir.join("a.txt")).unwrap(), "A");
        assert_eq!(fs::read_to_string(target_dir.join("b.txt")).unwrap(), "B");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn omits_directory_without_recursive_flag_and_copies_with_r() {
        let dir = temp_dir("recursive");
        let src_dir = dir.join("src");
        let nested = src_dir.join("sub");
        fs::create_dir_all(&nested).unwrap();
        fs::write(nested.join("data.txt"), "nested").unwrap();
        let dst_dir = dir.join("dst");

        let (code, _, err) = run_cp(&[&src_dir.to_string_lossy(), &dst_dir.to_string_lossy()]);
        assert_eq!(code, 1);
        assert!(err.contains("omitting directory"));
        assert!(!dst_dir.exists());

        let (code, _, err) =
            run_cp(&["-r", &src_dir.to_string_lossy(), &dst_dir.to_string_lossy()]);
        assert_eq!(code, 0);
        assert!(err.is_empty());
        assert_eq!(
            fs::read_to_string(dst_dir.join("sub/data.txt")).unwrap(),
            "nested"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prevents_copying_file_onto_itself_and_dir_into_itself() {
        let dir = temp_dir("self");
        let file = dir.join("same.txt");
        fs::write(&file, "keep").unwrap();

        let (code, _, err) = run_cp(&[&file.to_string_lossy(), &file.to_string_lossy()]);
        assert_eq!(code, 1);
        assert!(err.contains("same file"));

        let src_dir = dir.join("tree");
        fs::create_dir(&src_dir).unwrap();
        let inside = src_dir.join("nested_copy");
        let (code, _, err) = run_cp(&["-r", &src_dir.to_string_lossy(), &inside.to_string_lossy()]);
        assert_eq!(code, 1);
        assert!(err.contains("into itself"));

        let _ = fs::remove_dir_all(&dir);
    }
}
