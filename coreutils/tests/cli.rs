use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "rshell-coreutils-cli-{}-{}-{label}",
        std::process::id(),
        id
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn standalone_echo_works() {
    let out = Command::new(env!("CARGO_BIN_EXE_echo"))
        .args(["-n", "hello", "rust"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "hello rust");
}

#[test]
fn standalone_pwd_matches_current_dir() {
    let dir = temp_dir("pwd");
    let expected = format!("{}\n", fs::canonicalize(&dir).unwrap().display());
    let out = Command::new(env!("CARGO_BIN_EXE_pwd"))
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8(out.stdout).unwrap(), expected);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn standalone_cat_reads_stdin_and_files() {
    let dir = temp_dir("cat");
    let file = dir.join("note.txt");
    fs::write(&file, "from file\n").unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_cat"))
        .args([file.to_str().unwrap(), "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();

    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"from stdin\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "from file\nfrom stdin\n"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn standalone_cp_copies_files_and_dirs() {
    let dir = temp_dir("cp");
    let src_dir = dir.join("src");
    fs::create_dir(&src_dir).unwrap();
    fs::write(src_dir.join("a.txt"), "payload").unwrap();
    let dst_dir = dir.join("dst");

    let out = Command::new(env!("CARGO_BIN_EXE_cp"))
        .args(["-r", src_dir.to_str().unwrap(), dst_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(
        fs::read_to_string(dst_dir.join("a.txt")).unwrap(),
        "payload"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn standalone_mkdir_touch_ls_mv_rm_workflow() {
    let dir = temp_dir("workflow");
    let sub = dir.join("a/b");

    let out = Command::new(env!("CARGO_BIN_EXE_mkdir"))
        .args(["-p", sub.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success());

    let f1 = sub.join("first.txt");
    let out = Command::new(env!("CARGO_BIN_EXE_touch"))
        .arg(&f1)
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(f1.is_file());

    let f2 = sub.join("second.txt");
    let out = Command::new(env!("CARGO_BIN_EXE_mv"))
        .args([f1.to_str().unwrap(), f2.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(!f1.exists() && f2.is_file());

    let out = Command::new(env!("CARGO_BIN_EXE_ls"))
        .arg(&sub)
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "second.txt\n");

    let out = Command::new(env!("CARGO_BIN_EXE_rm"))
        .args(["-rf", dir.join("a").to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(!dir.join("a").exists());

    let _ = fs::remove_dir_all(&dir);
}
