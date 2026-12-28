use super::*;

fn result<'a>(v: &'a Value, id: &str) -> &'a str {
    let msg = v["messages"].as_array().unwrap().last().unwrap();
    assert_eq!(msg["tool_call_id"], id);
    msg["content"].as_str().unwrap()
}

pub(super) async fn files(
    name: &str,
    root: &Path,
    seed: u64,
    mut config: Value,
    peer: TcpListener,
    o: &mut Observed,
) -> Check {
    let stale = name == "acp-stale";
    let lost = name == "acp-write-lost";
    let path = root.join("workspace/note.txt");
    fs::write(&path, "disk").unwrap();
    config["services"]["client_read"] = true.into();
    config["services"]["client_write"] = true.into();
    let mut ed = Editor::new(root, config, seed);
    ed.init(json!({"fs":{"readTextFile":true,"writeTextFile":true}}))
        .await;
    let sid = ed.create().await;
    for text in ["unsaved", if stale { "changed" } else { "unsaved" }] {
        ed.callbacks
            .push_back(("fs/read_text_file", json!({"content":text})))
    }
    if !stale {
        ed.callbacks.push_back((
            "fs/write_text_file",
            if lost { Value::Null } else { json!({}) },
        ))
    }
    let serve = async {
        let (mut socket, v) = next(&peer, false).await;
        assert!(v.to_string().contains("client_read_file"));
        reply(
            &mut socket,
            tool("client_read_file", "read", json!({"path":"note.txt"})),
        )
        .await;
        let (mut socket, v) = next(&peer, false).await;
        let body = result(&v, "read");
        assert!(body.contains("unsaved"), "editor read was refused");
        let read: Value = serde_json::from_str(body).unwrap();
        reply(&mut socket,tool("client_apply_patch","edit",json!({"path":"note.txt","revision":read["revision"],"old":"unsaved","new":"updated"}))).await;
        if lost {
            return;
        }
        let (mut socket, v) = next(&peer, false).await;
        assert_eq!(result(&v, "edit").contains("\"saved\":true"), !stale);
        reply(&mut socket, say("checked")).await
    };
    let id = ed
        .start("session/prompt", payload(&sid, "use the editor"))
        .await;
    let (end, ()) = tokio::join!(ed.wait(id), serve);
    if lost {
        assert_eq!(end["error"]["code"], -32013);
        ed.reject("session/prompt", payload(&sid, "repeat"), -32013)
            .await;
    } else {
        assert_eq!(end["result"]["stopReason"], "end_turn");
    }
    o.check(
        ed.permissions == if lost { 4 } else { 5 }
            && ed.received.iter().all(|m| {
                m["params"]["sessionId"] == sid && m["params"]["path"] == path.to_str().unwrap()
            }),
        "one-shot read and edit approvals with scoped callbacks",
    )?;
    o.check(
        fs::read_to_string(path).unwrap() == "disk"
            && (stale || ed.received[2]["params"]["content"] == "updated"),
        "revision rechecked before replacement, disk untouched",
    )?;
    o.requests = if lost { 2 } else { 3 };
    o.reads = 2;
    o.writes = usize::from(!stale);
    ed.shutdown().await;
    Ok(())
}

pub(super) async fn interaction(
    root: &Path,
    seed: u64,
    mut config: Value,
    peer: TcpListener,
    o: &mut Observed,
) -> Check {
    config["services"]["ask_user"] = true.into();
    config["services"]["terminals"] =
        json!({"inspect":{"executable":"/fixture/inspect","arguments":["--check"]}});
    let mut ed = Editor::new(root, config, seed);
    ed.init(json!({"terminal":true,"elicitation":{"form":{}}}))
        .await;
    let sid = ed.create().await;
    ed.callbacks.extend([
        (
            "elicitation/create",
            json!({"action":"accept","content":{"answer":"inspect"}}),
        ),
        ("terminal/create", json!({"terminalId":"t1"})),
        ("terminal/wait_for_exit", json!({"exitCode":0})),
        (
            "terminal/output",
            json!({"output":"synthetic output","truncated":false}),
        ),
        ("terminal/release", json!({})),
    ]);
    let serve = async {
        let (mut socket, v) = next(&peer, false).await;
        assert!(v.to_string().contains("ask_user"));
        reply(
            &mut socket,
            tool("ask_user", "ask", json!({"question":"Which program?"})),
        )
        .await;
        let (mut socket, v) = next(&peer, false).await;
        assert!(result(&v, "ask").contains("inspect"));
        reply(
            &mut socket,
            tool(
                "update_plan",
                "plan",
                json!({"entries":[{"content":"inspect","priority":"high","status":"pending"}]}),
            ),
        )
        .await;
        let (mut socket, v) = next(&peer, false).await;
        assert!(result(&v, "plan").contains("displayed"));
        reply(
            &mut socket,
            tool("client_terminal", "run", json!({"program":"inspect"})),
        )
        .await;
        let (mut socket, v) = next(&peer, false).await;
        assert!(result(&v, "run").contains("synthetic output"));
        reply(&mut socket, say("done")).await
    };
    let (stop, ()) = tokio::join!(ed.prompt(&sid, "review"), serve);
    assert_eq!(stop, "end_turn");
    o.check(
        ed.received[0]["params"]["mode"] == "form"
            && ed.permissions == 6
            && ed.updates.iter().any(|u| u["sessionUpdate"] == "plan"),
        "form reply does not authorize the plan or program",
    )?;
    let launch = &ed.received[1]["params"];
    o.check(
        launch["args"] == json!(["--check"])
            && launch["command"] == "/fixture/inspect"
            && launch["env"] == json!([])
            && launch["cwd"] == ed.project.to_str().unwrap()
            && ed.received[2..]
                .iter()
                .all(|m| m["params"]["terminalId"] == "t1"),
        "configured program only, bounded output and release",
    )?;
    o.requests = 4;
    ed.shutdown().await;
    Ok(())
}

pub(super) async fn remote(
    root: &Path,
    seed: u64,
    mut config: Value,
    peer: TcpListener,
    o: &mut Observed,
) -> Check {
    let url = format!("http://{}/chat", peer.local_addr().unwrap());
    config["servers"] = json!([{"id":"allowed","label":"selected server","connect":"eager","exposure":"eager",
      "endpoint":{"kind":"http","url":url},"grants":{"tools":{"lookup":{"alias":"mcp_lookup","effect":"read"}}}}]);
    let mut ed = Editor::new(root, config, seed);
    let caps = ed.init(json!({})).await;
    assert_eq!(caps["agentCapabilities"]["mcpCapabilities"]["http"], true);
    let mut p = ed.location();
    p["mcpServers"] = json!([{"type":"http","name":"allowed","url":url,"headers":[]}]);
    let mut invalid = p.clone();
    invalid["mcpServers"][0]["headers"] = json!([{"name":"X-Synthetic","value":"unapproved"}]);
    ed.reject("session/new", invalid, -32010).await;
    let sid = ed.request("session/new", p).await["sessionId"]
        .as_str()
        .unwrap()
        .to_owned();
    ed.grant = false;
    assert_eq!(ed.prompt(&sid, "deny connection").await, "refusal");
    ed.grant = true;
    let serve = async {
        for (method, body) in [
            (
                "server/discover",
                json!({"supportedVersions":["2026-07-28"],"capabilities":{"tools":{}}}),
            ),
            (
                "tools/list",
                json!({"tools":[{"name":"lookup","inputSchema":{"type":"object"}},{"name":"forbidden","inputSchema":{"type":"object"}}]}),
            ),
            (
                "tools/call",
                json!({"content":[{"type":"text","text":"scoped response"}]}),
            ),
        ] {
            if method == "tools/call" {
                let (mut socket, v) = next(&peer, false).await;
                let schemas = v["tools"].to_string();
                assert!(schemas.contains("mcp_lookup") && !schemas.contains("forbidden"));
                reply(&mut socket, tool("mcp_lookup", "read", json!({}))).await;
            }
            let (mut socket, v) = next(&peer, false).await;
            assert_eq!(v["method"], method);
            if method == "tools/call" {
                assert_eq!(v["params"]["name"], "lookup");
            }
            let mut body = body;
            body["resultType"] = "complete".into();
            reply(
                &mut socket,
                json!({"jsonrpc":"2.0","id":v["id"],"result":body}),
            )
            .await;
        }
        let (mut socket, v) = next(&peer, false).await;
        assert!(result(&v, "read").contains("scoped response"));
        reply(&mut socket, say("done")).await
    };
    let (stop, ()) = tokio::join!(ed.prompt(&sid, "use the service"), serve);
    o.check(
        stop == "end_turn" && ed.permissions == 5,
        "exact endpoint, separate connection and invocation approvals, scoped catalog",
    )?;
    o.requests = 5;
    ed.shutdown().await;
    Ok(())
}

pub(super) async fn restricted(
    root: &Path,
    seed: u64,
    mut config: Value,
    peer: TcpListener,
    o: &mut Observed,
) -> Check {
    config["services"]["client_read"] = true.into();
    config["policy"] = json!({"rules":[
        {"id":"blocked","when":{"tool":"read_file","path_prefix":"restricted.txt"},"decision":"deny"},
        {"id":"limited","when":{"tool":"read_file","path_prefix":"limited"},"decision":"allow","max_uses":1}],
        "hooks":[{"id":"filtered","event":"post_tool","priority":1,"when":{"tool":"read_file"},"action":{"kind":"redact","literal":"withhold-me"}}]});
    let mut ed = Editor::new(root, config, seed);
    ed.init(json!({"fs":{"readTextFile":true}})).await;
    std::os::unix::fs::symlink(root.join("vault"), root.join("workspace/link")).unwrap();
    for (i, path) in ["restricted.txt", "link", "limited", "limited", "other"]
        .into_iter()
        .enumerate()
    {
        let sid = ed.create().await;
        if i == 2 || i == 4 {
            ed.callbacks.push_back((
                "fs/read_text_file",
                json!({"content":if i==2{"visible"}else{"withhold-me"}}),
            ));
        }
        let serve = async {
            let (mut socket, v) = next(&peer, false).await;
            assert!(!v["tools"].to_string().contains("client_apply_patch"));
            reply(
                &mut socket,
                tool("client_read_file", "read", json!({"path":path})),
            )
            .await;
            let (mut socket, v) = next(&peer, false).await;
            assert_eq!(result(&v, "read").contains("visible"), i == 2);
            assert!(!v.to_string().contains("withhold-me"));
            reply(&mut socket, say("done")).await;
        };
        let (stop, ()) = tokio::join!(ed.prompt(&sid, "review buffer"), serve);
        assert_eq!(stop, "end_turn");
        ed.request("session/close", json!({"sessionId":sid})).await;
    }
    o.check(
        ed.received.len() == 2 && ed.permissions == 12,
        "deny rule, symlink, use cap across sessions, filtered editor content",
    )?;
    ed.shutdown().await;
    o.check(
        scenarios::clean(root, "withhold-me"),
        "filtered document not retained",
    )?;
    o.requests = 10;
    o.reads = 2;
    Ok(())
}

pub(super) async fn images(
    root: &Path,
    seed: u64,
    mut config: Value,
    peer: TcpListener,
    o: &mut Observed,
) -> Check {
    use antigem_media::request::{Action, Format};
    use base64::{Engine, engine::general_purpose::STANDARD};
    for vision in [true, false] {
        let mut profile = crate::p07::profile(
            if vision {
                Format::ChatVision
            } else {
                Format::Images
            },
            format!("http://{}/chat", peer.local_addr().unwrap()),
        );
        profile.models[1].actions = vec![if vision {
            Action::Vision
        } else {
            Action::Generate
        }];
        config["images"] = json!({"profile":profile,"vision":vision.then_some("art")});
        let mut ed = Editor::new(root, config.clone(), seed);
        let info = ed.init(json!({})).await;
        assert_eq!(
            info["agentCapabilities"]["promptCapabilities"]["image"],
            vision
        );
        let sid = ed.create().await;
        let raw = STANDARD.encode(crate::p07::image(32, 32, 255));
        let image = json!({"type":"image","mimeType":"image/png","data":raw});
        let mut p = payload(&sid, "review");
        if vision {
            p["prompt"].as_array_mut().unwrap().push(image);
            let mut invalid = p.clone();
            invalid["prompt"][1]["mimeType"] = "image/jpeg".into();
            ed.reject("session/prompt", invalid, -32602).await;
        } else {
            ed.reject(
                "session/prompt",
                json!({"sessionId":sid,"prompt":[image]}),
                -32602,
            )
            .await;
        }
        let serve = async {
            let (mut socket, v) = next(&peer, false).await;
            if vision {
                assert!(
                    v["messages"][0]["content"][1]["image_url"]["url"]
                        .as_str()
                        .unwrap()
                        .starts_with("data:image/png;base64,")
                );
                reply(&mut socket, say("blue sample")).await;
            } else {
                assert!(v["tools"].to_string().contains("generate_image"));
                reply(
                    &mut socket,
                    tool(
                        "generate_image",
                        "art",
                        json!({"prompt":"sample","model":"art"}),
                    ),
                )
                .await;
                let (mut socket, v) = next(&peer, false).await;
                assert_eq!(v["prompt"], "sample");
                reply(&mut socket, json!({"data":[{"b64_json":raw}]})).await;
            }
            let (mut socket, v) = next(&peer, false).await;
            assert!(!v.to_string().contains("iVBOR"));
            if vision {
                assert!(v.to_string().contains("blue sample"))
            } else {
                assert!(result(&v, "art").contains("artifacts"))
            }
            reply(&mut socket, say("complete")).await
        };
        let (answer, ()) = tokio::join!(ed.request("session/prompt", p), serve);
        assert_eq!(answer["stopReason"], "end_turn");
        ed.request("session/close", json!({"sessionId":sid})).await;
        let mut params = ed.location();
        params["sessionId"] = sid.into();
        ed.updates.clear();
        ed.request("session/load", params).await;
        o.check(
            ed.permissions == if vision { 2 } else { 3 }
                && ed.updates.iter().any(|m| m.to_string().contains("iVBOR")),
            "approved image delivered by handle on replay without another inference",
        )?;
        ed.shutdown().await;
    }
    o.requests = 5;
    Ok(())
}

pub(super) async fn stdio(
    root: &Path,
    seed: u64,
    mut config: Value,
    peer: TcpListener,
    o: &mut Observed,
) -> Check {
    let binary = std::env::current_exe().unwrap();
    let sha = antigem_native::program::program_digest(binary.to_str().unwrap()).unwrap();
    let work = root.join("workspace");
    fs::write(work.join("mcp-fixture"), b"").unwrap();
    let key = root.join("vault/credential-mcp-helper");
    fs::write(&key, crate::p09::KEY).unwrap();
    fs::set_permissions(&key, fs::Permissions::from_mode(0o600)).unwrap();
    let args = json!(["--mcp-helper", "modern"]);
    config["servers"] = json!([{"id":"helper","label":"scoped fixture","connect":"eager","exposure":"eager",
      "endpoint":{"kind":"stdio","directory":work,"executable":binary,"sha256":sha,"arguments":args,"credential_env":"FIXTURE_AUTH","trusted_process":true},
      "grants":{"tools":{"lookup":{"alias":"mcp_lookup","effect":"read","headers":["area"]}}}}]);
    let mut ed = Editor::new(root, config, seed);
    ed.init(json!({})).await;
    ed.request("authenticate", json!({"methodId":"host"})).await;
    let mut params = ed.location();
    params["mcpServers"] = json!([{"name":"helper","command":binary,"args":args,"env":[]}]);
    let mut bad = params.clone();
    bad["mcpServers"][0]["args"][1] = "other".into();
    ed.reject("session/new", bad, -32010).await;
    let sid = ed.request("session/new", params).await["sessionId"]
        .as_str()
        .unwrap()
        .to_owned();
    let serve = async {
        let (mut socket, v) = next(&peer, false).await;
        assert!(v["tools"].to_string().contains("mcp_lookup"));
        assert!(!v.to_string().contains(crate::p09::KEY));
        reply(
            &mut socket,
            tool("mcp_lookup", "local", json!({"query":"test","area":"café"})),
        )
        .await;
        let (mut socket, v) = next(&peer, false).await;
        assert!(result(&v, "local").contains("found"));
        reply(&mut socket, say("done")).await;
    };
    let (stop, ()) = tokio::join!(ed.prompt(&sid, "query helper"), serve);
    assert_eq!(stop, "end_turn");
    ed.shutdown().await;
    fs::remove_file(key).unwrap();
    o.check(
        scenarios::clean(root, crate::p09::KEY),
        "only the exact reviewed subprocess receives the host credential",
    )?;
    o.requests = 2;
    Ok(())
}
