use crate::Io;
use std::fs::{self, Metadata};
use std::io::Result;
use std::path::Path;

#[derive(Default)]
struct Options {
    all: bool,
    almost_all: bool,
    long: bool,
}

/// List directory contents.
///
/// Supports `-a` (include dotfiles, `.` and `..`), `-A` (include dotfiles
/// except `.` and `..`), `-l` (long listing format), and `-1`.
pub fn run(args: &[String], io: &mut Io<'_>) -> Result<i32> {
    let mut opts = Options::default();
    let mut paths: Vec<&str> = Vec::new();
    let mut parsing_flags = true;

    for arg in args {
        if parsing_flags && arg == "--" {
            parsing_flags = false;
            continue;
        }
        if parsing_flags && arg.starts_with('-') && arg.len() > 1 {
            for ch in arg[1..].chars() {
                match ch {
                    'a' => opts.all = true,
                    'A' => opts.almost_all = true,
                    'l' => opts.long = true,
                    '1' => {}
                    other => {
                        writeln!(io.stderr, "ls: invalid option -- '{other}'")?;
                        return Ok(1);
                    }
                }
            }
            continue;
        }
        paths.push(arg.as_str());
    }

    if paths.is_empty() {
        paths.push(".");
    }

    let mut status = 0;
    let mut files: Vec<(&str, Metadata)> = Vec::new();
    let mut dirs: Vec<&str> = Vec::new();

    for path_str in &paths {
        match fs::symlink_metadata(path_str) {
            Ok(meta) => {
                // Follow symlink when checking whether an explicit operand is a directory.
                let is_dir = fs::metadata(path_str).map(|m| m.is_dir()).unwrap_or(false);
                if is_dir {
                    dirs.push(path_str);
                } else {
                    files.push((path_str, meta));
                }
            }
            Err(e) => {
                writeln!(io.stderr, "ls: cannot access '{path_str}': {e}")?;
                status = 1;
            }
        }
    }

    files.sort_by(|a, b| a.0.cmp(b.0));
    dirs.sort_unstable();

    let show_headers = paths.len() > 1;
    let mut printed_section = false;

    for (name, meta) in &files {
        print_entry(name, meta, &opts, io)?;
        printed_section = true;
    }

    for dir_str in dirs {
        if printed_section {
            writeln!(io.stdout)?;
        }
        if show_headers {
            writeln!(io.stdout, "{dir_str}:")?;
        }
        if let Err(e) = list_dir(Path::new(dir_str), &opts, io) {
            writeln!(io.stderr, "ls: cannot open directory '{dir_str}': {e}")?;
            status = 1;
        }
        printed_section = true;
    }

    io.stdout.flush()?;
    Ok(status)
}

fn list_dir(dir: &Path, opts: &Options, io: &mut Io<'_>) -> Result<()> {
    let mut entries: Vec<(String, Metadata)> = Vec::new();

    if opts.all {
        if let Ok(meta) = fs::symlink_metadata(dir) {
            entries.push((".".to_string(), meta));
        }
        if let Ok(meta) = fs::symlink_metadata(dir.join("..")) {
            entries.push(("..".to_string(), meta));
        }
    }

    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !opts.all && !opts.almost_all && name.starts_with('.') {
            continue;
        }
        let meta = entry.metadata()?;
        entries.push((name, meta));
    }

    entries.sort_by(|a, b| a.0.cmp(&b.0));

    for (name, meta) in &entries {
        print_entry(name, meta, opts, io)?;
    }

    Ok(())
}

fn print_entry(name: &str, meta: &Metadata, opts: &Options, io: &mut Io<'_>) -> Result<()> {
    if opts.long {
        let mode = format_mode(meta);
        let size = meta.len();
        writeln!(io.stdout, "{mode} {size:>8} {name}")?;
    } else {
        writeln!(io.stdout, "{name}")?;
    }
    Ok(())
}

fn format_mode(meta: &Metadata) -> String {
    let file_type = if meta.is_dir() {
        'd'
    } else if meta.file_type().is_symlink() {
        'l'
    } else {
        '-'
    };

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let bits = meta.permissions().mode();
        let mut s = String::with_capacity(10);
        s.push(file_type);
        for shift in [6, 3, 0] {
            let tri = (bits >> shift) & 0o7;
            s.push(if tri & 0o4 != 0 { 'r' } else { '-' });
            s.push(if tri & 0o2 != 0 { 'w' } else { '-' });
            s.push(if tri & 0o1 != 0 { 'x' } else { '-' });
        }
        s
    }

    #[cfg(not(unix))]
    {
        let ro = meta.permissions().readonly();
        if ro {
            format!("{file_type}r--r--r--")
        } else {
            format!("{file_type}rw-rw-rw-")
        }
    }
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
            "rshell-ls-test-{}-{}-{label}",
            std::process::id(),
            id
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn run_ls(args: &[&str]) -> (i32, String, String) {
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
    fn hides_dotfiles_unless_a_or_upper_a() {
        let dir = temp_dir("dotfiles");
        fs::write(dir.join("alpha.txt"), "1234").unwrap();
        fs::write(dir.join(".hidden"), "x").unwrap();

        let (code, out, err) = run_ls(&[&dir.to_string_lossy()]);
        assert_eq!(code, 0);
        assert!(err.is_empty());
        assert_eq!(out, "alpha.txt\n");

        let (code, out, _) = run_ls(&["-A", &dir.to_string_lossy()]);
        assert_eq!(code, 0);
        assert_eq!(out, ".hidden\nalpha.txt\n");

        let (code, out, _) = run_ls(&["-a", &dir.to_string_lossy()]);
        assert_eq!(code, 0);
        assert!(out.contains(".\n"));
        assert!(out.contains("..\n"));
        assert!(out.contains(".hidden\n"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn supports_long_format_and_reports_missing_paths() {
        let dir = temp_dir("long");
        let file = dir.join("note.txt");
        fs::write(&file, "hello").unwrap();

        let (code, out, err) = run_ls(&["-l", &dir.to_string_lossy()]);
        assert_eq!(code, 0);
        assert!(err.is_empty());
        assert!(out.contains("5 note.txt"));
        assert!(out.starts_with('-'));

        let missing = dir.join("nope");
        let (code, _, err) = run_ls(&[&missing.to_string_lossy()]);
        assert_eq!(code, 1);
        assert!(err.contains("cannot access"));

        let _ = fs::remove_dir_all(&dir);
    }
}
