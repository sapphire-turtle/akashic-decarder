use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn cli_plays_to_completion_with_first_actions() {
    let data = concat!(env!("CARGO_MANIFEST_DIR"), "/../../data");
    let mut child = Command::new(env!("CARGO_BIN_EXE_akashic-cli"))
        .args(["--seed", "1", "--data", data])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let input = "0\n".repeat(500);
    // The CLI may exit before reading all input; a broken pipe is fine.
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    assert!(
        stdout.contains("Victory") || stdout.contains("Defeat"),
        "{stdout}"
    );
}

#[test]
fn cli_rejects_bad_input_and_quits() {
    let data = concat!(env!("CARGO_MANIFEST_DIR"), "/../../data");
    let mut child = Command::new(env!("CARGO_BIN_EXE_akashic-cli"))
        .args(["--seed", "1", "--data", data])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"999\nhello\nattack U0>U99\nquit\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success());
    assert!(stdout.matches("Error:").count() >= 3, "{stdout}");
}
