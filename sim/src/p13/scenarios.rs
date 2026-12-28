use super::*;
pub(super) async fn drive(
    name: &str,
    root: &Path,
    seed: u64,
    mut config: Value,
    peer: TcpListener,
    o: &mut Observed,
) -> Check {
    match name {
        "acp-files" | "acp-stale" | "acp-write-lost" => {
            services::files(name, root, seed, config, peer, o).await?
        }
        "acp-standard" => {
            let mut ed = Editor::new(root, config, seed);
            ed.reject("session/new", ed.location(), -32600).await;
            let info = ed.init(json!({})).await;
            ed.reject("session/new",json!({"cwd":ed.project,"mcpServers":[],"configOptions":[{"configId":"mode","value":"review"},{"configId":"mode","value":"coding"}]}),-32602).await;
            ed.reject("session/new",json!({"cwd":ed.project,"mcpServers":[],"systemPrompt":{"mode":"override","content":[{"type":"text","text":"untrusted"}]}}),-32602).await;
            o.check(
                info["protocolVersion"] == 1
                    && info["agentCapabilities"]["loadSession"] == true
                    && info["agentCapabilities"].get("_meta").is_none(),
                "standard v1 without private extensions",
            )?;
            ed.reject("initialize", json!({"protocolVersion":1}), -32011)
                .await;
            ed.reject(
                "session/new",
                json!({"cwd":"relative","mcpServers":[]}),
                -32010,
            )
            .await;
            ed.reject("session/new",json!({"cwd":ed.project,"mcpServers":[{"name":"unknown","command":"/missing","args":[],"env":[]}]}),-32010).await;
            ed.request("session/options", json!({"cwd":ed.project}))
                .await;
            o.check(
                ed.request("session/list", json!({})).await["sessions"] == json!([]),
                "session options and refusals create no records",
            )?;
            let sid = ed.create().await;
            ed.reject("_antigem/context/preview", json!({"sessionId":sid}), -32601)
                .await;
            let serve = async {
                let (mut socket, data) = next(&peer, false).await;
                let text = data["messages"].as_array().unwrap().last().unwrap()["content"]
                    .as_str()
                    .unwrap();
                assert!(
                    text.contains("using UTF-8 🌱")
                        && text.contains("file:///example.txt")
                        && text.contains("No content was fetched")
                );
                reply(&mut socket, say("Response 🌱")).await
            };
            let req = json!({"sessionId":sid,"prompt":[{"type":"text","text":"using UTF-8 🌱"},{"type":"resource_link","uri":"file:///example.txt","name":"selection"}]});
            let (result, ()) = tokio::join!(ed.request("session/prompt", req), serve);
            o.check(
                result["stopReason"] == "end_turn"
                    && ed.permissions == 1
                    && ed
                        .updates
                        .iter()
                        .any(|u| u["content"]["text"] == "Response 🌱"),
                "approved standard prompt and ordered public response",
            )?;
            ed.request("session/close", json!({"sessionId":sid})).await;
            ed.request("session/close", json!({"sessionId":sid})).await;
            ed.shutdown().await;
            o.requests = 1;
        }
        "acp-replay" => {
            config["max_sessions"] = 2.into();
            let mut ed = Editor::new(root, config.clone(), seed);
            ed.init(json!({})).await;
            let mut initial = ed.location();
            initial["configOptions"] = json!([{"configId":"mode","value":"review"},{"configId":"model","value":"withdrawn"}]);
            let created = ed.request("session/new", initial).await;
            let sid = created["sessionId"].as_str().unwrap();
            o.check(
                created["modes"]["currentModeId"] == "review"
                    && created["configOptions"][1]["currentValue"] == "base",
                "applied valid setup choice and ignored unavailable value",
            )?;
            for _ in 0..200 {
                assert_eq!(ed.prompt(sid, "/status").await, "end_turn")
            }
            ed.request(
                "session/set_title",
                json!({"sessionId":sid,"title":"Example title"}),
            )
            .await;
            ed.shutdown().await;
            let mut ed = Editor::new(root, config, seed);
            ed.init(json!({})).await;
            let mut params = ed.location();
            params["sessionId"] = json!(sid);
            let listing = ed.request("session/list", json!({})).await;
            o.check(
                listing["sessions"][0]["title"] == "Example title",
                "same owner restores session metadata",
            )?;
            ed.request("session/resume", params.clone()).await;
            o.check(ed.events == 0, "resume does not replay")?;
            ed.request("session/close", json!({"sessionId":sid})).await;
            // Fill the second slot while a slow reader is replaying the first.
            let held = ed.create().await;
            let load = ed.start("session/load", params.clone()).await;
            loop {
                let item = ed.read().await;
                if item["params"]["update"]["sessionUpdate"] == "user_message_chunk" {
                    break;
                }
            }
            ed.reject("session/new", ed.location(), -32004).await;
            ed.send(
                json!({"jsonrpc":"2.0","method":"$/cancel_request","params":{"requestId":load}}),
            )
            .await;
            let cancelled = ed.wait(load).await;
            o.check(
                cancelled["error"]["code"] == antigem_acp::Fault::CANCELLED.code && ed.events < 400,
                "slow replay holds its slot and can be cancelled before the final page",
            )?;
            ed.request("session/close", json!({"sessionId":held})).await;
            let before = ed.events;
            ed.request("session/load", params).await;
            let count = ed.events - before;
            o.check(
                count == 400 && ed.permissions == 0,
                "load replays every message before reply with no extra inference",
            )?;
            let mut fork = ed.location();
            fork["sessionId"] = json!(sid);
            let other = ed.request("session/fork", fork).await;
            assert_ne!(other["sessionId"], sid);
            ed.request("session/delete", json!({"sessionId":other["sessionId"]}))
                .await;
            ed.shutdown().await;
            o.metrics = json!({"updates":count,"parentMessages":200,"retainedUpdates":32,"trackedPeak":Budget::process().stats().peak});
        }
        "acp-refusal" => {
            fs::write(root.join("workspace/note.txt"), "before\n").unwrap();
            let mut ed = Editor::new(root, config, seed);
            ed.init(json!({})).await;
            let sid = ed.create().await;
            ed.grant = false;
            o.check(
                ed.prompt(&sid, "decline upload").await == "refusal",
                "provider transfer denial has no upload",
            )?;
            ed.grant = true;
            ed.tool_grant = false;
            let service = async {
                let (mut socket, v) = next(&peer, false).await;
                assert!(v.to_string().contains("request an edit"));
                reply(
                    &mut socket,
                    tool("read_file", "read-one", json!({"path":"note.txt"})),
                )
                .await;
                let (mut socket, v) = next(&peer, false).await;
                let pair = v["messages"].as_array().unwrap().last().unwrap();
                assert_eq!(pair["tool_call_id"], "read-one");
                let body: Value = serde_json::from_str(pair["content"].as_str().unwrap()).unwrap();
                assert_eq!(body["text"], "before\n");
                reply(&mut socket,tool("apply_patch","write-one",json!({"path":"note.txt","revision":body["revision"],"old":"before","new":"after"}))).await;
                let (mut socket, v) = next(&peer, false).await;
                let pair = v["messages"].as_array().unwrap().last().unwrap();
                assert_eq!(pair["tool_call_id"], "write-one");
                assert_eq!(pair["content"], "denied");
                reply(&mut socket, say("No change")).await;
            };
            let (answer, ()) = tokio::join!(ed.prompt(&sid, "request an edit"), service);
            assert_eq!(answer, "end_turn");
            o.check(
                ed.permissions == 5
                    && fs::read_to_string(root.join("workspace/note.txt")).unwrap() == "before\n"
                    && ed.updates.iter().any(|v| v["content"][0]["type"] == "diff"),
                "native proposal displays a diff then refuses a denied write",
            )?;
            ed.shutdown().await;
            o.requests = 3;
            o.reads = 1;
        }

        "acp-cancel" => {
            config["models"]["base"]["profile"]["stream"] = true.into();
            let mut ed = Editor::new(root, config, seed);
            ed.init(json!({})).await;
            let sid = ed.create().await;
            let id = ed.start("session/prompt", payload(&sid, "unsent")).await;
            let approval = loop {
                let msg = ed.read().await;
                if msg["method"] == "session/request_permission" {
                    break msg;
                }
            };
            ed.send(json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":sid}}))
                .await;
            ed.send(json!({"jsonrpc":"2.0","id":approval["id"],"result":{"outcome":{"outcome":"cancelled"}}})).await;
            o.check(
                ed.wait(id).await["result"]["stopReason"] == "cancelled",
                "pending permission cancelled exactly once",
            )?;
            ed.permission(&approval, true).await;
            let id = ed.start("session/prompt", payload(&sid, "stream")).await;
            loop {
                let msg = ed.read().await;
                if msg["method"] == "session/request_permission" {
                    assert_ne!(msg["id"], approval["id"]);
                    ed.permission(&msg, true).await;
                    break;
                }
            }
            let (mut socket, request) = next(&peer, false).await;
            o.check(
                request["stream"] == true
                    && request.to_string().contains("stream")
                    && !request.to_string().contains("unsent"),
                "late decision has no effect on the next prompt",
            )?;
            let first = "data: {\"choices\":[{\"delta\":{\"content\":\"part one\\n\"}}]}\n\n";
            let body = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: 9999\r\n\r\n{first}"
            );
            socket.write_all(body.as_bytes()).await.unwrap();
            loop {
                let v = ed.read().await;
                if v["params"]["update"]["sessionUpdate"] == "agent_message_chunk" {
                    break;
                }
            }
            ed.send(json!({"jsonrpc":"2.0","method":"$/cancel_request","params":{"requestId":id}}))
                .await;
            let answer = ed.wait(id).await;
            let _ = socket.write_all(b"data: [DONE]\n\n").await;
            o.check(
                answer["result"]["stopReason"] == "cancelled",
                "cancel during streamed text stops the turn",
            )?;
            ed.request("session/close", json!({"sessionId":sid})).await;
            ed.shutdown().await;
            o.requests = 1
        }
        "acp-auth" => {
            config["models"]["base"]["profile"]["credential"] = "preview".into();
            let mut ed = Editor::new(root, config, seed);
            ed.init(json!({})).await;
            ed.reject("session/new", ed.location(), -32000).await;
            ed.reject("authenticate", json!({"methodId":"unknown"}), -32602)
                .await;
            ed.reject("authenticate", json!({"methodId":"host"}), -32000)
                .await;
            let token = root.join("vault/credential-preview");
            fs::write(&token, SECRET).unwrap();
            fs::set_permissions(&token, fs::Permissions::from_mode(0o644)).unwrap();
            ed.reject("authenticate", json!({"methodId":"host"}), -32000)
                .await;
            fs::set_permissions(&token, fs::Permissions::from_mode(0o600)).unwrap();
            ed.request("authenticate", json!({"methodId":"host"})).await;
            o.check(
                ed.request("auth/status", json!({})).await["state"] == "authenticated",
                "authentication bound to explicit, owner-only key file",
            )?;
            let sid = ed.create().await;
            let serve = async {
                let (mut socket, _) = next(&peer, true).await;
                reply(&mut socket, say(&format!("shown {SECRET}"))).await
            };
            let (result, ()) = tokio::join!(ed.prompt(&sid, "safe input"), serve);
            assert_eq!(result, "end_turn");
            o.check(
                ed.updates
                    .iter()
                    .any(|m| m["content"]["text"] == "shown [redacted]"),
                "echo removed before editor and transcript",
            )?;
            ed.request("logout", json!({})).await;
            ed.reject("session/prompt", payload(&sid, "later"), -32000)
                .await;
            ed.shutdown().await;
            fs::remove_file(token).unwrap();
            o.check(
                clean(root, SECRET),
                "no credential bytes in persisted files",
            )?;
            o.requests = 1
        }
        "acp-extensions" => {
            let mut ed = Editor::new(root, config.clone(), seed);
            let first = ed
                .init(json!({"_meta":{"ai.antigem/inspector":1,"ai.antigem/side":2}}))
                .await;
            o.check(
                first["agentCapabilities"]["_meta"] == json!({"ai.antigem/inspector":1}),
                "only mutually enabled extension advertised",
            )?;
            let sid = ed.create().await;
            ed.request("_antigem/context/preview", json!({"sessionId":sid}))
                .await;
            ed.reject("_antigem/side/ask", json!({"sessionId":sid}), -32601)
                .await;
            ed.shutdown().await;
            let mut ed = Editor::new(root, config, seed);
            ed.init(json!({"_meta":{"ai.antigem/inspector":1,"ai.antigem/side":1}}))
                .await;
            let mut location = ed.location();
            location["sessionId"] = json!(sid);
            ed.request("session/resume", location).await;
            let before = ed
                .request("_antigem/context/preview", json!({"sessionId":sid}))
                .await;
            ed.reject(
                "_antigem/side/ask",
                json!({"sessionId":sid,"question":SIDE}),
                -32010,
            )
            .await;
            let preview = ed
                .request(
                    "_antigem/side/ask",
                    json!({"sessionId":sid,"question":SIDE,"volatile":true}),
                )
                .await;
            let confirm = json!({"sessionId":sid,"approve":preview["approval"],"volatile":true});
            let question = ed.request("_antigem/side/ask", confirm.clone());
            let serve = async {
                let (mut socket, v) = next(&peer, false).await;
                assert!(
                    v.to_string().contains(SIDE) && v["store"] == false && v.get("tools").is_none()
                );
                reply(&mut socket, say("side response only")).await
            };
            let (answer, ()) = tokio::join!(question, serve);
            assert_eq!(answer["text"], "side response only");
            ed.reject("_antigem/side/ask", confirm, -32011).await;
            let after = ed
                .request("_antigem/context/preview", json!({"sessionId":sid}))
                .await;
            o.check(
                before == after,
                "one-time side ticket leaves main cursor intact",
            )?;
            ed.shutdown().await;
            o.check(
                clean(root, SIDE) && clean(root, "side response only"),
                "no retained side content",
            )?;
            o.requests = 1
        }
        "acp-control" => {
            let model = config["models"]["base"]["profile"].clone();
            config["agents"] = json!({"revision":1,"targets":{"one":{"host":"desktop","backend":{"kind":"api","profile":model}}},
                "roles":{"review":{"name":"Review","invocation":"ask","select":{"mode":"pinned","target":"one"},"targets":["one"]}}});
            let mut ed = Editor::new(root, config, seed);
            ed.init(json!({"_meta":{"ai.antigem/agents":1}})).await;
            let id = ed.create().await;
            let list = ed
                .request("_antigem/agents/list", json!({"sessionId":id}))
                .await;
            assert_eq!(list[0]["id"], "review");
            ed.reject(
                "_antigem/agents/control",
                json!({"sessionId":id,"action":"approve","arguments":{}}),
                -32601,
            )
            .await;
            let control = "_antigem/agents/control";
            let params = json!({"sessionId":id,"action":"spawn","arguments":{"role":"review","nonce":"one","text":"review only"}});
            let a = ed.request(control, params.clone()).await;
            let wait=ed.request(control,json!({"sessionId":id,"action":"wait","arguments":{"children":[a["child"]],"mode":"all","timeout_ms":10000}}));
            let serve = async {
                let (mut socket, v) = next(&peer, false).await;
                assert!(v.to_string().contains("review only"));
                reply(&mut socket, say("child answer")).await
            };
            let (status, ()) = tokio::join!(wait, serve);
            assert_eq!(status[0]["state"], "finished");
            let duplicate = ed.request(control, params).await;
            let report = ed
                .request(
                    control,
                    json!({"sessionId":id,"action":"result","arguments":{"child":a["child"]}}),
                )
                .await;
            o.check(
                a == duplicate
                    && report["findings"]["summary"] == "child answer"
                    && ed.permissions == 3,
                "task only, one child receipt across retransmission, no approval via tool argument",
            )?;
            ed.shutdown().await;
            o.requests = 1
        }
        "acp-interactive" => services::interaction(root, seed, config, peer, o).await?,
        "acp-mcp" => services::remote(root, seed, config, peer, o).await?,
        "acp-restricted" => services::restricted(root, seed, config, peer, o).await?,
        "acp-images" => services::images(root, seed, config, peer, o).await?,
        "acp-terminal-stop" => races::terminal(root, seed, config, peer, o).await?,
        "acp-concurrent" => races::concurrent(root, seed, config, peer, o).await?,
        "acp-expiry" => races::expiry(root, seed, config, peer, o).await?,
        "acp-lost" => races::lost(root, seed, config, peer, o).await?,
        "acp-stdio" => services::stdio(root, seed, config, peer, o).await?,
        _ => return Err("unknown editor case".into()),
    }
    Ok(())
}
pub(super) fn clean(root: &Path, needle: &str) -> bool {
    fs::read_dir(root.join("vault")).unwrap().all(|e| {
        let path = e.unwrap().path();
        !path.is_file()
            || !fs::read(path)
                .unwrap()
                .windows(needle.len())
                .any(|w| w == needle.as_bytes())
    })
}
