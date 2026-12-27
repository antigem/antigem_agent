use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
};
const PROFILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/blank.json");
fn run(args: &[&str], input: &str) -> std::process::Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_antigem"))
        .env_clear()
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if !input.is_empty() {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
    }
    child.wait_with_output().unwrap()
}
#[test]
fn inspect_and_edit() {
    let before = run(&["preview", PROFILE], "Only this");
    assert!(before.status.success());
    let view: Value = serde_json::from_slice(&before.stdout).unwrap();
    assert_eq!(view["manifest"]["max_attempts"], 1);
    let body: Value = serde_json::from_str(view["body"].as_str().unwrap()).unwrap();
    assert_eq!(
        body,
        json!({"model":"fixture","messages":[{"role":"user","content":"Only this"}]})
    );
    let edited = run(&["set", PROFILE, "/recovery/max_retries", "2"], "");
    assert!(edited.status.success());
    let next: Value = serde_json::from_slice(&edited.stdout).unwrap();
    assert_eq!(next["revision"], 2);
    assert_eq!(next["recovery"]["max_retries"], 2);
    assert!(
        !run(&["set", PROFILE, "/recovery/max_retries", "-1"], "")
            .status
            .success()
    );
    assert!(
        !run(&["set", PROFILE, "/credential", "\"example\""], "")
            .status
            .success()
    );
}
#[test]
fn unauthorized_send_and_offline_decode() {
    assert!(!run(&["chat", PROFILE], "").status.success());
    let reply = run(
        &["decode", PROFILE],
        include_str!("../../sim/cases/chat.json"),
    );
    assert!(reply.status.success());
    assert!(String::from_utf8(reply.stdout).unwrap().contains("done"));
    assert!(!run(&["decode", PROFILE], "{}").status.success());
}
