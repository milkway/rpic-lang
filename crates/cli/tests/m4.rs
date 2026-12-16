//! `rpic --m4`: the source is expanded by the built-in m4 (the rm4 crate)
//! before pic sees it — `m4 -I dir lib.m4 fig.m4 | rpic` in one process.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn run_in(dir: &std::path::Path, args: &[&str], stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rpic"))
        .args(args)
        .current_dir(dir)
        .env_remove("M4PATH")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn rpic");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

/// A scratch directory with a macro library in `lib/` and two sources.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rpic-m4-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    std::fs::write(
        dir.join("lib/shapes.m4"),
        "define(`labelled', `box \"$1\" wid WIDTH')dnl\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("fig.m4"),
        ".PS\ninclude(`shapes.m4')dnl\nlabelled(`one'); arrow; labelled(`two')\n.PE\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("fig.pic"),
        ".PS\nbox \"one\" wid 1.5; arrow; box \"two\" wid 1.5\n.PE\n",
    )
    .unwrap();
    dir
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn m4_source_renders_like_its_expansion() {
    let dir = scratch("render");
    let plain = run_in(&dir, &["--svg", "fig.pic"], "");
    assert!(plain.status.success());
    // a source named *.m4 needs no --m4
    let m4 = run_in(&dir, &["-I", "lib", "-D", "WIDTH=1.5", "fig.m4"], "");
    assert!(m4.status.success(), "{}", text(&m4.stderr));
    assert_eq!(text(&m4.stdout), text(&plain.stdout));
    // joined forms, as m4 takes them
    let joined = run_in(&dir, &["-Ilib", "-DWIDTH=1.5", "--m4", "fig.m4"], "");
    assert_eq!(text(&joined.stdout), text(&plain.stdout));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn files_before_the_last_are_read_first() {
    let dir = scratch("inputs");
    let plain = run_in(&dir, &["--svg", "fig.pic"], "");
    // the library as a file of its own, found through -I, then the source
    // from standard input
    let src = ".PS\nlabelled(`one'); arrow; labelled(`two')\n.PE\n";
    let out = run_in(
        &dir,
        &["--m4", "-I", "lib", "-D", "WIDTH=1.5", "shapes.m4", "-"],
        src,
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), text(&plain.stdout));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn m4_expand_prints_the_pic_text() {
    let dir = scratch("expand");
    let out = run_in(
        &dir,
        &["--m4-expand", "-I", "lib", "-D", "WIDTH=2", "fig.m4"],
        "",
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(
        text(&out.stdout),
        ".PS\nbox \"one\" wid 2; arrow; box \"two\" wid 2\n.PE\n"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn m4_failures_and_warnings_are_reported() {
    let dir = scratch("errors");
    // a file that is not there fails the run, naming the source's line
    let missing = run_in(&dir, &["fig.m4"], "");
    assert!(!missing.status.success());
    let err = text(&missing.stderr);
    assert!(
        err.contains("m4:fig.m4:2: cannot open `shapes.m4'"),
        "{err}"
    );
    assert!(missing.stdout.is_empty());
    // a warning does not: it goes to standard error and the figure is drawn
    let warn = run_in(&dir, &["--m4", "-"], ".PS\nbox len(`a', `b')\n.PE\n");
    assert!(warn.status.success(), "{}", text(&warn.stderr));
    let err = text(&warn.stderr);
    assert!(
        err.contains("excess arguments to builtin `len' ignored"),
        "{err}"
    );
    assert!(text(&warn.stdout).starts_with("<svg"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_built_in_m4_runs_no_commands_and_survives_runaway_macros() {
    let dir = scratch("sandbox");
    let marker = dir.join("made-by-m4");
    let src = format!(".PS\nsyscmd(`touch {}')box\n.PE\n", marker.display());
    let out = run_in(&dir, &["--m4", "-"], &src);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(!marker.exists(), "syscmd ran a command");
    // recursion without end is m4's error, not a crash of rpic
    let out = run_in(&dir, &["--m4", "-"], "define(`f', `f(f($1))')f(x)\n");
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("stack overflow"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn m4_options_need_m4() {
    let dir = scratch("flags");
    let out = run_in(&dir, &["-I", "lib", "fig.pic"], "");
    assert!(!out.status.success());
    assert!(text(&out.stderr).contains("`-I` and `-D` are m4's"));
    // without m4 a second file is still an error
    let out = run_in(&dir, &["fig.pic", "fig.pic"], "");
    assert!(text(&out.stderr).contains("multiple input files are not supported"));
    std::fs::remove_dir_all(&dir).ok();
}
