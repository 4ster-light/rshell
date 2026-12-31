use crate::Io;
use std::fs::File;
use std::io::{self, Read, Result, Write};

const BUF_SIZE: usize = 8192;

/// Concatenate files to standard output.
///
/// With no arguments, or with `-`, read standard input.
pub fn run(args: &[String], io: &mut Io<'_>) -> Result<i32> {
    let mut status = 0;

    if args.is_empty() {
        io::copy(&mut io.stdin, &mut io.stdout)?;
        io.stdout.flush()?;
        return Ok(0);
    }

    for arg in args {
        if arg == "-" {
            io::copy(&mut io.stdin, &mut io.stdout)?;
            continue;
        }

        match File::open(arg) {
            Ok(mut file) => {
                if let Ok(meta) = file.metadata()
                    && meta.is_dir()
                {
                    writeln!(io.stderr, "cat: {arg}: Is a directory")?;
                    status = 1;
                    continue;
                }

                if let Err(err) = copy_stream(&mut file, io.stdout) {
                    match err {
                        CopyError::Read(e) => {
                            writeln!(io.stderr, "cat: {arg}: {e}")?;
                            status = 1;
                        }
                        CopyError::Write(e) => return Err(e),
                    }
                }
            }
            Err(e) => {
                writeln!(io.stderr, "cat: {arg}: {e}")?;
                status = 1;
            }
        }
    }

    io.stdout.flush()?;
    Ok(status)
}

enum CopyError {
    Read(io::Error),
    Write(io::Error),
}

fn copy_stream(
    reader: &mut dyn Read,
    writer: &mut dyn Write,
) -> std::result::Result<(), CopyError> {
    let mut buf = [0u8; BUF_SIZE];
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(CopyError::Read(e)),
        };
        writer.write_all(&buf[..n]).map_err(CopyError::Write)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Cursor;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "rshell-cat-test-{}-{}-{label}",
            std::process::id(),
            id
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn reads_stdin_when_no_args() {
        let mut stdin = Cursor::new(b"hello from stdin\n");
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut io_ctx = Io::new(&mut stdin, &mut stdout, &mut stderr);

        let code = run(&[], &mut io_ctx).unwrap();
        assert_eq!(code, 0);
        assert_eq!(String::from_utf8(stdout).unwrap(), "hello from stdin\n");
        assert!(stderr.is_empty());
    }

    #[test]
    fn concatenates_files_and_stdin_dash() {
        let dir = temp_dir("concat");
        let f1 = dir.join("a.txt");
        let f2 = dir.join("b.txt");
        fs::write(&f1, "one\n").unwrap();
        fs::write(&f2, "three\n").unwrap();

        let args = vec![
            f1.to_string_lossy().into_owned(),
            "-".to_string(),
            f2.to_string_lossy().into_owned(),
        ];
        let mut stdin = Cursor::new(b"two\n");
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut io_ctx = Io::new(&mut stdin, &mut stdout, &mut stderr);

        let code = run(&args, &mut io_ctx).unwrap();
        assert_eq!(code, 0);
        assert_eq!(String::from_utf8(stdout).unwrap(), "one\ntwo\nthree\n");
        assert!(stderr.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn continues_past_missing_file_and_directory() {
        let dir = temp_dir("errors");
        let good = dir.join("good.txt");
        let missing = dir.join("missing.txt");
        fs::write(&good, "ok\n").unwrap();

        let args = vec![
            missing.to_string_lossy().into_owned(),
            dir.to_string_lossy().into_owned(),
            good.to_string_lossy().into_owned(),
        ];
        let mut stdin = io::empty();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut io_ctx = Io::new(&mut stdin, &mut stdout, &mut stderr);

        let code = run(&args, &mut io_ctx).unwrap();
        assert_eq!(code, 1);
        assert_eq!(String::from_utf8(stdout).unwrap(), "ok\n");
        let err_str = String::from_utf8(stderr).unwrap();
        assert!(err_str.contains("missing.txt"));
        assert!(err_str.contains("Is a directory"));

        let _ = fs::remove_dir_all(&dir);
    }
}
