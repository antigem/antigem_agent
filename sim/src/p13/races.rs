use super::*;

impl Editor {
    async fn callback(&mut self, method: &str) -> Value {
        loop {
            let p = self.read().await;
            if p["method"] == "session/update"
                || p["method"] == "auth/status_update"
                || p["method"] == "$/cancel_request"
            {
                continue;
            }
            assert_eq!(p["method"], method);
            return p;
        }
    }
    async fn respond(&mut self, p: &Value, result: Value) {
        self.send(json!({"jsonrpc":"2.0","id":p["id"],"result":result}))
            .await
    }
    async fn allow(&mut self) {
        let p = self.callback("session/request_permission").await;
        self.permission(&p, true).await
    }
    async fn cancel(&mut self, sid: &str) {
        self.send(json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":sid}}))
            .await
    }
}

pub(super) async fn terminal(
    root: &Path,
    seed: u64,
    mut config: Value,
    peer: TcpListener,
    o: &mut Observed,
) -> Check {
    config["services"]["terminals"] =
        json!({"inspect":{"executable":"/fixture/inspect","arguments":[]}});
    let mut ed = Editor::new(root, config.clone(), seed);
    ed.init(json!({"terminal":true})).await;
    let sid = ed.create().await;
    let id = ed.start("session/prompt", payload(&sid, "inspect")).await;
    ed.allow().await;
    let (mut socket, _) = next(&peer, false).await;
    reply(
        &mut socket,
        tool("client_terminal", "launch", json!({"program":"inspect"})),
    )
    .await;
    ed.allow().await;
    let p = ed.callback("terminal/create").await;
    ed.respond(&p, json!({"terminalId":"running"})).await;
    let wait = ed.callback("terminal/wait_for_exit").await;
    ed.cancel(&sid).await;
    for name in ["terminal/kill", "terminal/release"] {
        let p = ed.callback(name).await;
        assert_eq!(p["params"], json!({"sessionId":sid,"terminalId":"running"}));
        ed.respond(&p, json!({})).await
    }
    ed.respond(&wait, json!({"exitCode":0})).await;
    let end = ed.wait(id).await;
    o.check(
        end["result"]["stopReason"] == "cancelled",
        "cancelled terminal killed then released despite late exit",
    )?;
    ed.shutdown().await;
    let mut ed = Editor::new(root, config, seed);
    ed.init(json!({})).await;
    let mut p = ed.location();
    p["sessionId"] = json!(sid);
    ed.request("session/load", p).await;
    ed.reject("session/prompt", payload(&sid, "repeat"), -32013)
        .await;
    o.check(
        ed.permissions == 0,
        "uncertain terminal effect preserved across reconnect",
    )?;
    ed.shutdown().await;
    o.requests = 1;
    Ok(())
}

pub(super) async fn concurrent(
    root: &Path,
    seed: u64,
    mut config: Value,
    peer: TcpListener,
    o: &mut Observed,
) -> Check {
    config["max_sessions"] = 2.into();
    config["models"]["other"] = config["models"]["base"].clone();
    config["models"]["other"]["profile"]["model"] = "other".into();
    config["models"]["other"]["reasoning"] =
        json!({"low":[{"op":"add","path":"/reasoning_effort","value":"low"}]});
    let mut ed = Editor::new(root, config, seed);
    ed.init(json!({"_meta":{"ai.antigem/inspector":1}})).await;
    let a = ed.create().await;
    let b = ed.create().await;
    ed.reject("session/new", ed.location(), -32004).await;
    let first = ed
        .start("session/prompt", payload(&a, "never upload"))
        .await;
    let ticket = ed.callback("session/request_permission").await;
    ed.reject("session/prompt", payload(&a, "overlap"), -32004)
        .await;
    for (key, value) in [("model", "other"), ("reasoning", "low"), ("mode", "chat")] {
        let settings = ed
            .request(
                "session/set_config_option",
                json!({"sessionId":b,"configId":key,"value":value}),
            )
            .await;
        assert!(
            settings["configOptions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["id"] == key && v["currentValue"] == value)
        );
    }
    let serve = async {
        let (mut socket, v) = next(&peer, false).await;
        assert_eq!(v["model"], "other");
        assert_eq!(v["reasoning_effort"], "low");
        assert!(v.get("tools").is_none() && !v.to_string().contains("never upload"));
        reply(&mut socket, say("independent")).await
    };
    let (stop, ()) = tokio::join!(ed.prompt(&b, "ok"), serve);
    assert_eq!(stop, "end_turn");
    ed.cancel(&a).await;
    ed.permission(&ticket, true).await;
    o.check(
        ed.wait(first).await["result"]["stopReason"] == "cancelled",
        "cancel wins against a late approval while another session completes",
    )?;
    ed.request("session/close", json!({"sessionId":a})).await;
    ed.request("session/close", json!({"sessionId":b})).await;
    for _ in 0..19 {
        let s = ed.create().await;
        ed.request("session/close", json!({"sessionId":s})).await;
    }
    let page = ed.request("session/list", json!({})).await;
    let cursor = page["nextCursor"].as_str().unwrap();
    ed.reject(
        "session/list",
        json!({"cursor":format!("{cursor}bad")}),
        -32602,
    )
    .await;
    let last = ed.request("session/list", json!({"cursor":cursor})).await;
    o.check(
        page["sessions"].as_array().unwrap().len() == 20
            && last["sessions"].as_array().unwrap().len() == 1
            && !page["sessions"]
                .as_array()
                .unwrap()
                .contains(&last["sessions"][0]),
        "disjoint pages and invalid cursor refused",
    )?;
    ed.shutdown().await;
    o.requests = 1;
    Ok(())
}

pub(super) async fn expiry(
    root: &Path,
    seed: u64,
    mut config: Value,
    _peer: TcpListener,
    o: &mut Observed,
) -> Check {
    config["require_login"] = true.into();
    config["auth_ttl_ms"] = 1000.into();
    let mut ed = Editor::new(root, config, seed);
    ed.init(json!({})).await;
    tokio::time::pause();
    ed.request("authenticate", json!({"methodId":"host"})).await;
    let sid = ed.create().await;
    let id = ed
        .start("session/prompt", payload(&sid, "expire before upload"))
        .await;
    let p = ed.callback("session/request_permission").await;
    tokio::time::advance(Duration::from_secs(2)).await;
    assert_eq!(ed.wait(id).await["error"]["code"], -32000);
    ed.permission(&p, true).await;
    o.check(
        ed.request("auth/status", json!({})).await["state"] == "unauthenticated",
        "expired pending grant cancelled before upload",
    )?;
    ed.request("authenticate", json!({"methodId":"host"})).await;
    ed.reject("session/prompt", payload(&sid, "/help"), -32002)
        .await;
    let mut params = ed.location();
    params["sessionId"] = json!(sid);
    ed.request("session/resume", params).await;
    assert_eq!(ed.prompt(&sid, "/help").await, "end_turn");
    tokio::time::resume();
    ed.shutdown().await;
    Ok(())
}

pub(super) async fn lost(
    root: &Path,
    seed: u64,
    config: Value,
    peer: TcpListener,
    o: &mut Observed,
) -> Check {
    let mut ed = Editor::new(root, config.clone(), seed);
    ed.init(json!({})).await;
    let sid = ed.create().await;
    let id = ed
        .start("session/prompt", payload(&sid, "accepted once"))
        .await;
    ed.allow().await;
    let (socket, v) = next(&peer, false).await;
    assert!(v.to_string().contains("accepted once"));
    drop(socket);
    assert_eq!(ed.wait(id).await["error"]["code"], -32013);
    ed.shutdown().await;
    let mut ed = Editor::new(root, config.clone(), seed);
    ed.init(json!({})).await;
    let mut params = ed.location();
    params["sessionId"] = json!(sid);
    ed.request("session/load", params).await;
    ed.reject("session/prompt", payload(&sid, "repeat"), -32013)
        .await;
    o.check(
        ed.permissions == 0
            && ed
                .updates
                .iter()
                .filter(|u| u["sessionUpdate"] == "user_message_chunk")
                .count()
                == 1,
        "lost provider response retained for review without retry",
    )?;
    ed.shutdown().await;
    let host = Editor::host(root, config.clone());
    let session = antigem_contract::SessionId::new(&sid).unwrap();
    let owner = host.recover(&session).unwrap();
    assert!(host.recover(&session).is_err());
    let mut history = vec![];
    owner.store().export(&mut history).unwrap();
    assert!(
        String::from_utf8(history)
            .unwrap()
            .contains("accepted once")
    );
    owner
        .store()
        .acknowledge(antigem_store::Resolution::ObservedApplied)
        .unwrap();
    assert!(
        owner
            .store()
            .acknowledge(antigem_store::Resolution::ObservedApplied)
            .is_err()
    );
    drop(owner);
    drop(host);
    let mut ed = Editor::new(root, config, seed);
    ed.init(json!({})).await;
    let mut p = ed.location();
    p["sessionId"] = json!(sid);
    ed.request("session/resume", p).await;
    o.check(
        ed.prompt(&sid, "/status").await == "end_turn" && ed.permissions == 0,
        "exclusive local export and one resolution enable a new turn without replay",
    )?;
    ed.shutdown().await;
    o.requests = 1;
    Ok(())
}
