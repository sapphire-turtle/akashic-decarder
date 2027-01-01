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

fn run(args: &[&str]) -> std::process::Output {
    let data = concat!(env!("CARGO_MANIFEST_DIR"), "/../../data");
    Command::new(env!("CARGO_BIN_EXE_akashic-cli"))
        .args(["--data", data])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn random_player_batch_prints_summary() {
    let out = run(&["--player", "random", "--games", "5", "--seed", "3"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("games: 5"), "{stdout}");
    assert_eq!(
        stdout.lines().filter(|l| l.starts_with("game ")).count(),
        5,
        "{stdout}"
    );
}

#[test]
fn log_file_has_one_json_line_per_call() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log.jsonl");
    let out = run(&[
        "--player",
        "random",
        "--games",
        "2",
        "--log",
        log.to_str().unwrap(),
    ]);
    assert!(out.status.success());
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.lines().count() > 2);
    for line in text.lines() {
        let v: serde_json::Value = serde_json::from_str(line).unwrap();
        assert!(
            v.get("seed").is_some() && v.get("turn").is_some() && v.get("tool").is_some(),
            "{line}"
        );
    }
}

#[test]
fn openai_without_base_url_is_a_usage_error() {
    let out = run(&["--player", "openai"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--base-url"));
}

#[test]
fn acp_without_command_is_a_usage_error() {
    let out = run(&["--player", "acp"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--acp-command"));
}

#[test]
fn games_with_human_is_a_usage_error() {
    let out = run(&["--games", "3"]);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn openai_unreachable_server_aborts_and_summarizes() {
    let out = run(&[
        "--player",
        "openai",
        "--base-url",
        "http://127.0.0.1:9",
        "--games",
        "2",
    ]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("aborted: 2"), "{stdout}");
}
