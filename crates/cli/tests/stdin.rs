//! `rpic` reads the source from standard input (#489): `m4 … | rpic`,
//! `rpic < file.pic`, and the explicit `rpic -`.

use std::io::Write;
use std::process::{Command, Output, Stdio};

fn run(args: &[&str], stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rpic"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn rpic");
    // rpic may refuse its arguments and exit before it reads anything: the
    // write then fails with a broken pipe, which is not what is tested
    let _ = child.stdin.take().unwrap().write_all(stdin.as_bytes());
    child.wait_with_output().unwrap()
}

const SRC: &str = ".PS\nbox \"a\"\n.PE\n";

#[test]
fn piped_source_renders_like_a_file() {
    let dir = std::env::temp_dir().join(format!("rpic-stdin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("a.pic");
    std::fs::write(&file, SRC).unwrap();
    let from_file = run(&["--svg", file.to_str().unwrap()], "");
    std::fs::remove_dir_all(&dir).ok();
    assert!(from_file.status.success());

    for args in [&["--svg"][..], &["--svg", "-"], &["-"], &[]] {
        let out = run(args, SRC);
        assert!(out.status.success(), "{args:?}");
        assert_eq!(out.stdout, from_file.stdout, "{args:?}");
    }
}

#[test]
fn errors_name_stdin() {
    let out = run(&["-"], ".PS\nbxo\n.PE\n");
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.starts_with("rpic: <stdin>: 2:1:"), "{err}");
}

#[test]
fn no_file_and_nothing_piped_is_still_a_usage_error() {
    let out = run(&[], "");
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("USAGE:"));
    // an explicit `-` with an empty source is an empty picture, not an error
    assert!(run(&["-"], "").status.success());
}

#[test]
fn a_file_and_a_dash_are_two_inputs() {
    let out = run(&["a.pic", "-"], SRC);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("multiple input files"));
}

#[test]
fn copy_from_stdin_reads_the_working_directory() {
    // no file, so no directory of its own: `copy "x.pic"` is relative to
    // where rpic runs, as with dpic
    let dir = std::env::temp_dir().join(format!("rpic-stdin-copy-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("inc.pic"), "box \"inc\"\n").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rpic"))
        .arg("--svg")
        .current_dir(&dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn rpic");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b".PS\ncopy \"inc.pic\"\n.PE\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    std::fs::remove_dir_all(&dir).ok();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains(">inc<"));
}
