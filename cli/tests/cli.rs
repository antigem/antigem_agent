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

#[test]
fn editable_route_and_catalog() {
    let edited = run(
        &["edit", PROFILE],
        r#"[{"op":"replace","path":"/route/dialect","value":"responses"},{"op":"append","path":"/route/overlays","value":{"op":"add","path":"/reasoning","value":{"effort":"low"}}}]"#,
    );
    assert!(edited.status.success());
    let profile: Value = serde_json::from_slice(&edited.stdout).unwrap();
    assert_eq!(profile["route"]["dialect"], "responses");
    assert_eq!(profile["credential"], "prompt");
    let result = run(&["catalog", "info", "openai-codex"], "");
    assert!(result.status.success());
    let row: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(row["live_verified"], false);
    assert_eq!(row["opt_in"], true);
    assert!(!run(&["catalog", "info", "not-listed"], "").status.success());
    let preview = run(
        &[
            "preview",
            PROFILE,
            r#"{"layer":"invocation","settings":{"max_retries":2}}"#,
        ],
        "hello",
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&preview.stdout).unwrap()["manifest"]["max_attempts"],
        3
    );
}

#[test]
fn exported_profiles_require_new_authority() {
    let output = run(&["profile-copy", PROFILE, "new"], "");
    assert!(output.status.success());
    let profile: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(profile["id"], "new");
    assert_eq!(profile["route"]["preview_only"], true);
    assert!(profile["credential"].is_null());
    assert!(
        !run(&["profile-restore", PROFILE, PROFILE], "")
            .status
            .success()
    );
}

#[test]
fn capability_edits_stay_opt_in() {
    for (flag, dialect) in [("client_search", "responses"), ("cache_system", "messages")] {
        assert!(
            !run(&["set", PROFILE, &format!("/route/{flag}"), "true"], "")
                .status
                .success()
        );
        let operations = json!([{"op":"replace","path":"/route/dialect","value":dialect},{"op":"replace","path":format!("/route/{flag}"),"value":true}]);
        let out = run(&["edit", PROFILE], &operations.to_string());
        assert!(out.status.success());
        let updated: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(updated["route"][flag], true);
    }
}
