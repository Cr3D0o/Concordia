use std::process::{Command, Output};

fn run(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_arcas"))
        .args(arguments)
        .output()
        .expect("run arcas")
}

fn code(output: &Output) -> i32 {
    output.status.code().expect("an exit status")
}

#[test]
fn no_command_is_a_usage_error() {
    let output = run(&[]);
    assert_eq!(code(&output), 2);
    assert!(String::from_utf8_lossy(&output.stderr).contains("usage: arcas"));
}

#[test]
fn an_unknown_option_is_a_usage_error() {
    let output = run(&["inspect", "--not-an-option"]);
    assert_eq!(code(&output), 2);
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown option"));
}

#[test]
fn a_missing_launcher_value_is_a_usage_error() {
    let output = run(&["inspect", ".", "--launcher"]);
    assert_eq!(code(&output), 2);
    assert!(String::from_utf8_lossy(&output.stderr).contains("--launcher needs a value"));
}

#[test]
fn a_missing_root_is_an_invalid_toolkit_error() {
    let output = run(&["inspect", "/definitely/not/a/toolkit"]);
    assert_eq!(code(&output), 1);
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("\"valid\":false"));
    assert!(error.contains("\"error\""));
}
