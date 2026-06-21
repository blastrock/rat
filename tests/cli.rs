//! End-to-end tests that run the compiled `rat` binary.
//!
//! These exercise the real argument parsing, evaluation, formatting and exit
//! codes. Every invocation passes `--no-config` so the developer's own config
//! file cannot influence the results.

use std::io::Write;
use std::process::{Command, Output, Stdio};

/// Run `rat --no-config <args...>` with no stdin.
fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rat"))
        .arg("--no-config")
        .args(args)
        .output()
        .expect("failed to run rat")
}

/// Trimmed stdout of a successful one-shot evaluation.
fn eval(args: &[&str]) -> String {
    let out = run(args);
    assert!(
        out.status.success(),
        "expected success for {args:?}, stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim_end().to_string()
}

/// Run with the given stdin, returning trimmed stdout and success flag.
fn pipe(input: &str, args: &[&str]) -> (String, bool) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rat"))
        .arg("--no-config")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn rat");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim_end().to_string(),
        out.status.success(),
    )
}

#[test]
fn one_shot_arithmetic() {
    assert_eq!(eval(&["1 + 2 * 3"]), "7");
    assert_eq!(eval(&["(1 + 2) * 3"]), "9");
    assert_eq!(eval(&["2 ** 100"]), "1267650600228229401496703205376");
}

#[test]
fn one_shot_exact_fractions() {
    assert_eq!(eval(&["1/3 + 1/3"]), "2/3");
    // 0.1 + 0.2 is exactly 3/10 (shown as a fraction in the default auto mode).
    assert_eq!(eval(&["0.1 + 0.2"]), "3/10");
}

#[test]
fn one_shot_roots_and_constants() {
    assert_eq!(eval(&["sqrt(16)"]), "4");
    assert_eq!(eval(&["sqrt(2)"]), "1.414213562373");
    assert_eq!(eval(&["pi"]), "3.14159265359");
}

#[test]
fn output_base_flags() {
    assert_eq!(eval(&["--output-base", "16", "255"]), "0xff");
    assert_eq!(eval(&["--output-base", "10,16", "255"]), "255  0xff");
    assert_eq!(eval(&["--output-base", "16", "--no-prefix", "255"]), "ff");
    assert_eq!(eval(&["0xFF & 0x0F"]), "15");
}

#[test]
fn decimal_and_scientific_flags() {
    assert_eq!(
        eval(&["--fractions", "never", "--decimals", "4", "2/3"]),
        "0.6667"
    );
    assert_eq!(
        eval(&["--fractions", "never", "--decimals", "3", "1/8"]),
        "0.125"
    );
    assert_eq!(
        eval(&[
            "--fractions",
            "never",
            "--notation",
            "scientific",
            "--decimals",
            "4",
            "12345/10",
        ]),
        "1.2345e3"
    );
}

#[test]
fn errors_set_exit_code() {
    let out = run(&["1 / 0"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("division by zero"));

    let out = run(&["2 +"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("syntax error"));
}

#[test]
fn pipe_mode_shares_state() {
    // An assignment echoes the value it bound, so `a = 10` prints `10`.
    let (out, ok) = pipe("1 + 2\na = 10\na * 2\n_ + 1\n", &[]);
    assert!(ok);
    assert_eq!(out, "3\n10\n20\n21");
}

#[test]
fn pipe_mode_handles_set_command() {
    let (out, ok) = pipe("/set decimals 2\n1/3\n", &["--fractions", "never"]);
    assert!(ok);
    assert!(out.contains("0.33"), "stdout was: {out:?}");
}

#[test]
fn pipe_mode_reports_failure_exit_code() {
    // A bad line should make the overall run fail, but later lines still run.
    let (out, ok) = pipe("1 / 0\n2 + 2\n", &[]);
    assert!(!ok);
    assert!(out.contains('4'));
}
