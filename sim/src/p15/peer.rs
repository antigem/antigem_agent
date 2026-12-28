//! Independent, harness-owned ACP process. Only accepts fixture arguments.
use super::*;
use std::io::{BufRead, Write};

fn emit(item: Value) {
    let mut stdout = std::io::stdout().lock();
    let mut raw = serde_json::to_vec(&item).unwrap();
    raw.push(b'\n');
    for part in raw.chunks(11) {
        stdout.write_all(part).unwrap()
    }
    stdout.flush().unwrap()
}
fn update(u: Value) {
    emit(
        json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"native-9","update":u}}),
    )
}
fn options(model: &str, toggle: bool) -> Value {
    json!({"configOptions":[{"id":"route","category":"model","name":"Model","type":"select","currentValue":model,
       "options":[{"group":"local","name":"Local","options":[{"name":"Basic","value":"basic"},{"name":"Review","value":"review"}]}]},
       {"id":"verbose","name":"Verbose","type":"boolean","currentValue":toggle},{"id":"future","name":"Future","type":"absent"}]})
}
fn permission(id: u64, call: &str) {
    emit(
        json!({"jsonrpc":"2.0","id":id,"method":"session/request_permission","params":{"sessionId":"native-9",
        "toolCall":{"toolCallId":call,"title":"Peer claims permission","kind":"execute"},
        "options":[{"kind":"allow_always","optionId":"forever","name":"Always"},{"kind":"allow_once","optionId":"once","name":"Once"},
        {"kind":"reject_once","optionId":"no","name":"No"}]}}),
    )
}
pub(super) fn serve(args: &[String]) -> Check {
    let [_, mode] = args else {
        return Err("profile".into());
    };
    if !Path::new("acp-fixture").is_file()
        || std::env::var_os("HOME").is_some()
        || std::env::var("ACP_MODE").ok().as_ref() != Some(mode)
        || !matches!(
            mode.as_str(),
            "minimal" | "adapter" | "cancel" | "dies" | "v2" | "child" | "overflow" | "service"
        )
    {
        return Err("fixture scope".into());
    }
    let mut input = std::io::stdin().lock().lines();
    let mut read = || {
        input
            .next()
            .map(|line| serde_json::from_str::<Value>(&line.unwrap()).unwrap())
    };
    let mut selected = "basic";
    let mut toggle = false;
    let mut login = mode != "adapter";
    let mut prompts = 0;
    while let Some(m) = read() {
        let p = &m["params"];
        let id = &m["id"];
        let result = match m["method"].as_str().unwrap() {
            "initialize" => {
                assert_eq!(p["protocolVersion"], 1);
                if mode == "service" {
                    assert!(
                        p["clientCapabilities"]["fs"]["readTextFile"] == true
                            && p["clientCapabilities"]["elicitation"]["form"].is_object()
                    );
                }
                if mode == "v2" {
                    json!({"protocolVersion":2,"agentCapabilities":{}})
                } else if mode == "adapter" {
                    json!({"protocolVersion":1,"authMethods":[{"id":"host","name":"Local"}],
                    "agentCapabilities":{"loadSession":true,"auth":{"status":{},"logout":{}},"mcpCapabilities":{"http":true},
                    "promptCapabilities":{"image":true},"sessionCapabilities":{"list":{},"title":{},"resume":{},"close":{},"delete":{},"options":{}}}})
                } else {
                    json!({"protocolVersion":1,"agentCapabilities":{}})
                }
            }
            "authenticate" => {
                assert_eq!(p["methodId"], "host");
                login = true;
                json!({})
            }
            "auth/status" => json!({"state":if login{"authenticated"}else{"unauthenticated"}}),
            "logout" => {
                login = false;
                json!({})
            }
            "session/options" => options(selected, toggle),
            "session/list" => {
                json!({"sessions":[{"sessionId":"native-9","cwd":p["cwd"]},{"sessionId":"other","cwd":"/different"}]})
            }
            "session/new" | "session/resume" | "session/load" => {
                assert!(login);
                assert_eq!(p["cwd"], std::env::current_dir().unwrap().to_str().unwrap());
                if mode == "adapter" {
                    assert_eq!(
                        p["mcpServers"],
                        json!([{"name":"chosen","type":"http","url":"http://127.0.0.1:1/mcp","headers":[]}])
                    );
                } else {
                    assert_eq!(p["mcpServers"], json!([]))
                }
                let mut result = if mode == "adapter" || mode == "child" {
                    options(selected, toggle)
                } else {
                    json!({})
                };
                if m["method"] == "session/new" {
                    result["sessionId"] = "native-9".into()
                } else {
                    assert_eq!(p["sessionId"], "native-9");
                    if m["method"] == "session/load" {
                        update(
                            json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"prior reply"}}),
                        )
                    }
                }
                result
            }
            "session/set_config_option" => {
                match p["configId"].as_str() {
                    Some("route") if p["value"] == "review" => selected = "review",
                    Some("verbose") => toggle = p["value"].as_bool().unwrap(),
                    _ => panic!("unsupported option"),
                }
                options(selected, toggle)
            }
            "session/set_title" => json!({"title":p["title"]}),
            "session/close" | "session/delete" => json!({}),
            "session/prompt" => {
                assert_eq!(p["sessionId"], "native-9");
                if mode == "dies" {
                    std::process::exit(71)
                }
                if mode == "overflow" {
                    let mut stdout = std::io::stdout().lock();
                    writeln!(stdout, "{}", "x".repeat((2 << 20) + 8)).unwrap();
                    return Ok(());
                }
                prompts += 1;
                if mode == "service" {
                    for (n, file) in ["allowed.txt", "unlisted.txt", "link", "other.txt"]
                        .into_iter()
                        .enumerate()
                    {
                        emit(
                            json!({"jsonrpc":"2.0","id":900+n,"method":"fs/read_text_file","params":{"sessionId":"native-9",
                            "path":std::env::current_dir().unwrap().join(file),"line":2,"limit":1}}),
                        );
                        let response = read().unwrap();
                        assert_eq!(response["id"], 900 + n);
                        if n == 0 {
                            assert_eq!(response["result"]["content"], "visible\n")
                        } else {
                            assert!(response.get("error").is_some())
                        }
                    }
                    emit(
                        json!({"jsonrpc":"2.0","id":913,"method":"fs/write_text_file","params":{"sessionId":"native-9","path":"/denied","content":"never"}}),
                    );
                    assert_eq!(read().unwrap()["error"]["code"], -32601);
                    emit(
                        json!({"jsonrpc":"2.0","id":914,"method":"elicitation/create","params":{"sessionId":"native-9","message":"Choose one label","mode":"form","requestedSchema":{"type":"object","required":["answer"],"properties":{"answer":{"type":"string","maxLength":10}}}}}),
                    );
                    assert_eq!(read().unwrap()["result"]["content"]["answer"], "review");
                    emit(
                        json!({"jsonrpc":"2.0","id":915,"method":"elicitation/create","params":{"sessionId":"native-9","mode":"url"}}),
                    );
                    assert_eq!(read().unwrap()["result"]["action"], "decline");
                }
                if mode == "adapter" || mode == "child" {
                    assert_eq!(selected, "review");
                    let text = p["prompt"][0]["text"].as_str().unwrap();
                    assert!(!text.contains("private-parent"));
                    if text.starts_with("{\"history\":") {
                        let transfer: Value = serde_json::from_str(text).unwrap();
                        assert_eq!(transfer["history"].as_array().unwrap().len(), 1);
                        assert_eq!(transfer["history"][0]["parts"][0]["text"], "peer-approved");
                        assert_eq!(transfer["request"], "new ACP request");
                        assert!(!text.contains("private-fact") && !text.contains("native-9"));
                    }
                    if mode == "child" {
                        assert!(text.contains("focused review"))
                    }
                    permission(500, "first");
                    let answer = read().unwrap();
                    assert_eq!(answer["id"], 500);
                    assert_eq!(
                        answer["result"]["outcome"]["optionId"],
                        if mode == "adapter" { "once" } else { "no" }
                    );
                    permission(501, "first");
                    assert_eq!(read().unwrap()["result"]["outcome"]["outcome"], "cancelled");
                    update(
                        json!({"sessionUpdate":"available_commands_update","availableCommands":[{"name":"help","description":"Commands"}]}),
                    );
                    update(json!({"sessionUpdate":"usage_update","used":87,"size":4096}));
                }
                if mode == "cancel" && prompts == 1 {
                    permission(777, "hold");
                    let mut cancel = false;
                    let mut denied = false;
                    for _ in 0..2 {
                        let pkt = read().unwrap();
                        if pkt["method"] == "session/cancel" {
                            cancel = true
                        }
                        if pkt["id"] == 777 && pkt["result"]["outcome"]["outcome"] == "cancelled" {
                            denied = true
                        }
                    }
                    assert!(cancel && denied);
                    update(
                        json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"late"}}),
                    );
                    json!({"stopReason":"cancelled"})
                } else {
                    for text in ["reply 🌱 ", "sk-synthetic", "private777"] {
                        update(
                            json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}}),
                        );
                    }
                    json!({"stopReason":"end_turn"})
                }
            }
            "$/cancel_request" => continue,
            _ => panic!("unexpected request"),
        };
        if m["method"] == "session/prompt" && mode == "minimal" {
            let response = json!({"jsonrpc":"2.0","id":id,"result":result});
            let late = json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"native-9","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"late after terminal"}}}});
            let mut stdout = std::io::stdout().lock();
            writeln!(stdout, "{response}\n{late}").unwrap();
            stdout.flush().unwrap();
        } else {
            emit(json!({"jsonrpc":"2.0","id":id,"result":result}));
        }
    }
    Ok(())
}
