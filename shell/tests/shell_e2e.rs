use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("rshell-e2e-{}-{}-{label}", std::process::id(), id));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_c(cmd: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rshell"))
        .args(["-c", cmd])
        .output()
        .unwrap()
}

fn run_stdin(input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rshell"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn empty_stdin_exits_cleanly_on_eof() {
    let out = run_stdin("");
    assert!(out.status.success());
    assert!(out.stdout.is_empty());
    assert!(out.stderr.is_empty());
}

#[test]
fn minimal_env_without_user_or_home_does_not_fail() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rshell"))
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"echo ok\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "ok\n");
    assert!(out.stderr.is_empty());
}

#[test]
fn quotes_variables_and_conditional_lists() {
    let out = run_c(r#"export MSG="hello world" && echo "$MSG" '$MSG' $?"#);
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "hello world $MSG 0\n"
    );

    let out = run_c("cat /definitely/missing/rshell/file 2> /dev/null || echo recovered:$?");
    assert!(out.status.success());
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "recovered:1\n");
}

#[test]
fn pipes_and_redirections_work_across_coreutils() {
    let dir = temp_dir("pipes");
    let out_file = dir.join("out.txt");
    let err_file = dir.join("err.txt");

    let script = format!(
        "echo 'line 1' | cat | cat > {out} && echo 'line 2' >> {out} && cat < {out}",
        out = out_file.display()
    );
    let out = run_c(&script);
    assert!(out.status.success());
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "line 1\nline 2\n");

    let err_script = format!(
        "cat {} 2> {} || echo status:$?",
        dir.join("missing.txt").display(),
        err_file.display()
    );
    let out = run_c(&err_script);
    assert!(out.status.success());
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "status:1\n");
    assert!(
        fs::read_to_string(&err_file)
            .unwrap()
            .contains("missing.txt")
    );

    let combined = run_c(&format!(
        "cat {} 2>&1 | cat",
        dir.join("missing.txt").display()
    ));
    assert!(combined.status.success());
    assert!(
        String::from_utf8(combined.stdout)
            .unwrap()
            .contains("missing.txt")
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cd_oldpwd_home_and_exit_code() {
    let dir = temp_dir("cd");
    let sub = dir.join("sub");
    fs::create_dir(&sub).unwrap();
    let dir_canon = fs::canonicalize(&dir).unwrap();
    let sub_canon = fs::canonicalize(&sub).unwrap();

    let script = format!(
        "export HOME={home}\ncd {sub}\npwd\ncd -\npwd\ncd\npwd\nexit 5\n",
        home = dir_canon.display(),
        sub = sub_canon.display()
    );
    let out = run_stdin(&script);
    assert_eq!(out.status.code(), Some(5));
    let lines: Vec<&str> = std::str::from_utf8(&out.stdout).unwrap().lines().collect();
    assert_eq!(lines[0], sub_canon.to_string_lossy());
    assert_eq!(
        lines.last().copied(),
        Some(dir_canon.to_string_lossy().as_ref())
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn runs_script_file_and_reports_syntax_errors() {
    let dir = temp_dir("script");
    let script_path = dir.join("test.rsh");
    fs::write(&script_path, "# comment line\necho from-script\n").unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_rshell"))
        .arg(&script_path)
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "from-script\n");

    let bad = run_c("echo 'unterminated");
    assert_eq!(bad.status.code(), Some(2));
    assert!(
        String::from_utf8(bad.stderr)
            .unwrap()
            .contains("syntax error")
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn in_process_file_coreutils_work_in_pipelines() {
    let dir = temp_dir("coreutils_ops");
    let work = dir.join("ws/sub");
    let script = format!(
        "mkdir -p {work} && touch {work}/alpha.txt && mv {work}/alpha.txt {work}/beta.txt && ls {work} | cat && rm -rf {root}/ws",
        work = work.display(),
        root = dir.display()
    );
    let out = run_c(&script);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "beta.txt\n");
    assert!(!dir.join("ws").exists());

    let _ = fs::remove_dir_all(&dir);
}
