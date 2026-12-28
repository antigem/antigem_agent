mod discovery;
mod oauth;
use super::*;
use antigem_contract::*;
use antigem_engine::{Call, budget::Budget};
use antigem_mcp::{
    catalog::{Approved, Health, Hub},
    protocol::{Era, Session},
    transport::Review,
    *,
};
use antigem_providers::{editor::Dialect, privacy::Privacy};
use std::{
    io::{BufRead, Write},
    path::Path,
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::timeout,
};
pub(super) const KEY: &str = "synthetic-mcp-fixture";
fn id(s: &str) -> RequestId {
    RequestId::new(s).unwrap()
}
fn session() -> Session {
    let b: Value = serde_json::from_str(include_str!("../../../examples/replay.json")).unwrap();
    Session {
        actor: ActorId::new("operator").unwrap(),
        binding: serde_json::from_value(b["binding"].clone()).unwrap(),
        auth_generation: 1,
    }
}
fn new_hub() -> Hub {
    Hub::new(session(), Privacy::default(), Budget::process(), id("seed")).unwrap()
}
fn setup(endpoint: Value, listen: bool) -> Hub {
    let server:Server=serde_json::from_value(json!({"id":"test","label":"MCP fixture","endpoint":endpoint,"connect":"eager","exposure":"portable","notifications":listen,
        "limits":{"timeout_ms":2500,"refresh_ms":7000},"grants":{"tools":{"lookup":{"effect":"read","headers":["area"]}}}})).unwrap();
    let hub = new_hub();
    hub.add(server).unwrap();
    hub
}
fn connect(hub: &Hub) -> Result<Arc<dyn protocol::Peer>> {
    let review = Review::new(hub.server(&id("test"))?, session(), &Privacy::default())?;
    if review.preview().contains(KEY) {
        return Err(Error::Denied);
    }
    let stamp = review.stamp().to_string();
    let credential = review.bind(KEY.into())?;
    review.approve(&session(), &stamp, Some(credential), &Budget::process())
}
fn intent(h: &Hub, query: &str) -> Approved {
    let session = session();
    let hit = h.search(&session, "lookup", None).unwrap();
    let call = Call {
        id: CallId::new("remote").unwrap(),
        name: "call_tool".into(),
        arguments: json!({"handle":hit.hits[0].handle,"arguments":{"query":query,"area":"café"}}),
    };
    let surface = h
        .surface(&session, Dialect::ChatCompletions, &Default::default())
        .unwrap();
    let op = h.review(&session, &surface, &call).unwrap();
    let stamp = op.authorization();
    op.approve(&session, &call, &stamp).unwrap()
}
fn envelope(id: &Value, modern: bool, mut value: Value) -> Value {
    if modern {
        value["resultType"] = json!("complete")
    }
    json!({"jsonrpc":"2.0","id":id,"result":value})
}
fn reply(body: &Value, modern: bool) -> Value {
    let id = &body["id"];
    let method = body["method"].as_str().unwrap();
    let params = &body["params"];
    if method == "server/discover" || modern {
        assert_eq!(
            params["_meta"]["io.modelcontextprotocol/protocolVersion"],
            "2026-07-28"
        );
        assert_eq!(
            params["_meta"]["io.modelcontextprotocol/clientCapabilities"],
            json!({})
        );
    } else {
        assert!(params.get("_meta").is_none())
    }
    let value = match method {
        "server/discover" if !modern => {
            return json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"legacy"}});
        }
        "server/discover" => {
            json!({"supportedVersions":["2026-07-28"],"capabilities":{"tools":{"listChanged":true}}})
        }
        "initialize" => {
            assert_eq!(params["protocolVersion"], "2025-11-25");
            json!({"protocolVersion":"2025-11-25","serverInfo":{"name":"synthetic","version":"1"},"capabilities":{"tools":{"listChanged":true}}})
        }
        "subscriptions/listen" => {
            return json!({"jsonrpc":"2.0","method":"notifications/subscriptions/acknowledged","params":{"_meta":{"io.modelcontextprotocol/subscriptionId":id},"notifications":{"toolsListChanged":true}}});
        }
        "tools/list" if params["cursor"] == "second" => {
            json!({"tools":[{"name":"lookup","description":"search fixture","inputSchema":{"type":"object","properties":{"query":{"type":"string"},"area":{"type":"string","x-mcp-header":"area"}},"required":["query"]}}]})
        }
        "tools/list" => {
            json!({"tools":[{"name":"hidden","inputSchema":{"type":"object"}}],"nextCursor":"second"})
        }
        "tools/call" => {
            assert_eq!(params["name"], "lookup");
            json!({"content":[{"type":"text","text":"found"}],"structuredContent":{"count":1}})
        }
        _ => panic!("unexpected operation"),
    };
    envelope(id, modern, value)
}
fn changed(sub: &Value) -> Value {
    json!({"jsonrpc":"2.0","method":"notifications/tools/list_changed","params":{"_meta":{"io.modelcontextprotocol/subscriptionId":sub}}})
}
pub(super) fn helper(args: &[String]) -> Check {
    if !Path::new("mcp-fixture").is_file()
        || args.len() != 2
        || std::env::var("FIXTURE_AUTH").ok().as_deref() != Some(KEY)
        || std::env::var_os("HOME").is_some()
    {
        return Err("unapproved helper".into());
    }
    let modern = args[1] == "modern";
    let mut subscription = Value::Null;
    let mut stdout = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let body: Value =
            serde_json::from_str(&line.map_err(|_| "line")?).map_err(|_| "invalid message")?;
        if body["method"] == "notifications/initialized" {
            continue;
        }
        if body["method"] == "notifications/cancelled" {
            std::fs::write("cancelled", b"true").unwrap();
            continue;
        }
        if body["method"] == "subscriptions/listen" {
            subscription = body["id"].clone()
        }
        let q = &body["params"]["arguments"]["query"];
        if q == "crash" {
            std::process::exit(9)
        }
        if q == "stall" {
            continue;
        }
        if q == "overflow" {
            writeln!(stdout, "{}", "x".repeat(MAX_MESSAGE + 5)).ok();
            return Ok(());
        }
        let value = reply(&body, modern);
        writeln!(stdout, "{value}").map_err(|_| "write")?;
        if q == "change" {
            std::thread::sleep(Duration::from_millis(30));
            writeln!(stdout, "{}", changed(&subscription)).unwrap();
        }
        stdout.flush().unwrap();
    }
    Ok(())
}
async fn stdio(root: &Path, o: &mut Observed) -> Check {
    let binary = std::env::current_exe().unwrap();
    let sha = antigem_native::program::program_digest(binary.to_str().unwrap()).unwrap();
    for mode in ["modern", "legacy"] {
        let work = root.join(mode);
        fs::create_dir(&work).unwrap();
        fs::write(work.join("mcp-fixture"), b"").unwrap();
        let config = json!({"kind":"stdio","directory":work,"executable":binary,"sha256":sha,"arguments":["--mcp-helper",mode],"credential_env":"FIXTURE_AUTH","trusted_process":true});
        let h = setup(config.clone(), true);
        let peer = connect(&h).map_err(|e| format!("open {e}"))?;
        let diff = h
            .connect(&id("test"), peer, 1)
            .await
            .map_err(|e| format!("negotiate {e}"))?;
        o.check(
            diff.pages == 2
                && diff.added == 1
                && h.status()[0].era
                    == Some(if mode == "modern" {
                        Era::Modern
                    } else {
                        Era::Legacy
                    }),
            "separate stdio negotiation and paginated grants",
        )?;
        let out = h
            .invoke(intent(&h, "change"))
            .await
            .map_err(|e| format!("lookup {e}"))?;
        o.check(
            out.value["structuredContent"]["count"] == 1,
            "structured result",
        )?;
        timeout(Duration::from_secs(2), async {
            while h.status()[0].health == Health::Ready {
                tokio::task::yield_now().await
            }
        })
        .await
        .map_err(|_| "missing change")?;
        o.check(
            h.status()[0].health == Health::Stale,
            "list-change invalidation",
        )?;
        h.refresh(&id("test")).await.map_err(|_| "revalidate")?;
        let cancel = timeout(Duration::from_millis(100), h.invoke(intent(&h, "stall"))).await;
        timeout(Duration::from_secs(2), async {
            while !work.join("cancelled").exists() {
                tokio::time::sleep(Duration::from_millis(5)).await
            }
        })
        .await
        .map_err(|_| "missing cancellation")?;
        o.check(cancel.is_err(), "cancel notification reaches stdio peer")?;
        let uncertain = h
            .invoke(intent(
                &h,
                if mode == "modern" {
                    "crash"
                } else {
                    "overflow"
                },
            ))
            .await;
        o.check(
            matches!(uncertain, Err(Error::DeliveryUnknown))
                && h.status()[0].health == Health::Offline,
            "post-upload crash or overflow is uncertain and closes all grants",
        )?;
        h.shutdown();
        let mut changed = config;
        changed["sha256"] = json!("0".repeat(64));
        let rejected = setup(changed, false);
        o.check(
            matches!(connect(&rejected), Err(Error::RevisionConflict)),
            "changed program cannot launch",
        )?;
        o.requests += 3;
    }
    Ok(())
}
pub(super) fn run(case: &Case, root: &Path, o: &mut Observed) -> Check {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        match case.id.as_str() {
            "mcp-live-change" => discovery::live(o).await,
            "mcp-scale" => discovery::scale(o).await,
            "mcp-search-prefix" => discovery::prefixes(o).await,
            "mcp-stdio" => stdio(root, o).await,
            "mcp-oauth" => oauth::run(o).await,
            "mcp-http" => http(o).await,
            _ => Err("unknown mcp fixture".into()),
        }
    })
}

async fn peer_request(listener: &TcpListener) -> (tokio::net::TcpStream, String, Value) {
    let (mut socket, addr) = listener.accept().await.unwrap();
    assert!(addr.ip().is_loopback());
    let mut header = Vec::new();
    while !header.ends_with(b"\r\n\r\n") {
        header.push(socket.read_u8().await.unwrap());
        assert!(header.len() < 8192)
    }
    let header = String::from_utf8(header).unwrap();
    assert!(header.contains(&format!("authorization: Bearer {KEY}\r\n")));
    if !header.starts_with("POST ") {
        return (socket, header, Value::Null);
    }
    assert!(header.contains("accept: application/json, text/event-stream\r\n"));
    let len: usize = header
        .lines()
        .find_map(|l| l.strip_prefix("content-length: "))
        .unwrap()
        .parse()
        .unwrap();
    assert!(len < 8192);
    let mut body = vec![0; len];
    socket.read_exact(&mut body).await.unwrap();
    assert!(!std::str::from_utf8(&body).unwrap().contains(KEY));
    (socket, header, serde_json::from_slice(&body).unwrap())
}
async fn peer_response(
    socket: &mut tokio::net::TcpStream,
    status: u16,
    body: Option<Value>,
    extra: &str,
    sse: bool,
) {
    let body = body.map(|v| v.to_string()).unwrap_or_default();
    let (kind, body) = if sse {
        (
            "text/event-stream",
            format!(": keepalive\r\n\r\ndata: {body}\r\n\r\n"),
        )
    } else {
        ("application/json", body)
    };
    let head = format!(
        "HTTP/1.1 {status} fixture\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n",
        body.len()
    );
    socket.write_all(head.as_bytes()).await.unwrap();
    for bytes in body.as_bytes().chunks(5) {
        socket.write_all(bytes).await.unwrap();
    }
}
async fn script(listener: TcpListener, modern: bool) {
    let mut sub = None;
    let mut requests = 0;
    let mut calls = 0;
    loop {
        let (mut socket, header, body) = peer_request(&listener).await;
        requests += 1;
        assert!(requests <= 15);
        if modern {
            assert!(header.contains("mcp-protocol-version: 2026-07-28\r\n"));
            assert!(header.contains(&format!(
                "mcp-method: {}\r\n",
                body["method"].as_str().unwrap()
            )));
            assert!(!header.contains("mcp-session-id:"));
        } else if requests > 2 {
            assert!(header.contains("mcp-session-id: legacy-test\r\n"));
            assert!(header.contains("mcp-protocol-version: 2025-11-25\r\n"))
        }
        if header.starts_with("DELETE ") {
            assert!(!modern);
            peer_response(&mut socket, 204, None, "", false).await;
            break;
        }
        if body["method"] == "notifications/initialized"
            || body["method"] == "notifications/cancelled"
        {
            peer_response(&mut socket, 202, None, "", false).await;
            continue;
        }
        if header.starts_with("GET ") || body["method"] == "subscriptions/listen" {
            assert_eq!(modern, body["method"] == "subscriptions/listen");
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nConnection: close\r\n\r\n: open\n\n").await.unwrap();
            if modern {
                let ack = reply(&body, true);
                socket
                    .write_all(format!("data: {ack}\n\n").as_bytes())
                    .await
                    .unwrap()
            }
            sub = Some((socket, body["id"].clone()));
            continue;
        }
        if !modern && requests == 1 {
            peer_response(&mut socket, 400, Some(reply(&body, false)), "", false).await;
            continue;
        }
        if body["method"] == "tools/call" {
            calls += 1;
            if modern {
                assert!(header.contains("mcp-name: lookup\r\n"));
                assert!(header.contains("mcp-param-area: =?base64?Y2Fmw6k=?=\r\n"))
            }
            if calls == 2 {
                socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n: waiting\n\n").await.unwrap();
                assert!(socket.read_u8().await.is_err());
                if modern {
                    break;
                }
                continue;
            }
            peer_response(&mut socket, 200, Some(reply(&body, modern)), "", true).await;
            tokio::time::sleep(Duration::from_millis(50)).await;
            let (socket, id) = sub.as_mut().unwrap();
            socket
                .write_all(format!("data: {}\n\n", changed(id)).as_bytes())
                .await
                .unwrap();
        } else {
            let extra = if body["method"] == "initialize" {
                "Mcp-Session-Id: legacy-test\r\n"
            } else {
                ""
            };
            peer_response(
                &mut socket,
                200,
                Some(reply(&body, modern)),
                extra,
                body["params"]["cursor"] == "second",
            )
            .await;
        }
    }
    assert_eq!(calls, 2);
}
async fn http(o: &mut Observed) -> Check {
    for modern in [true, false] {
        let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let h = setup(
            json!({"kind":"http","url":format!("http://{}/mcp",socket.local_addr().unwrap()),"bearer":true}),
            true,
        );
        let task = tokio::spawn(script(socket, modern));
        let peer = connect(&h).map_err(|_| "approval")?;
        let diff = h
            .connect(&id("test"), peer, 1)
            .await
            .map_err(|e| format!("handshake {e}"))?;
        o.check(
            diff.added == 1 && diff.pages == 2,
            "version headers, bearer and pagination",
        )?;
        let out = h
            .invoke(intent(&h, "query"))
            .await
            .map_err(|e| format!("lookup {e}"))?;
        o.check(
            out.value["structuredContent"]["count"] == 1,
            "SSE operation reply",
        )?;
        timeout(Duration::from_secs(2), async {
            while h.status()[0].health == Health::Ready {
                tokio::time::sleep(Duration::from_millis(1)).await
            }
        })
        .await
        .map_err(|_| "subscription timeout")?;
        o.check(
            h.status()[0].health == Health::Stale,
            "event stream invalidates the earlier certificate",
        )?;
        h.refresh(&id("test")).await.map_err(|_| "refresh")?;
        o.check(
            timeout(Duration::from_millis(200), h.invoke(intent(&h, "stall")))
                .await
                .is_err(),
            "independently cancelled HTTP stream",
        )?;
        tokio::time::sleep(Duration::from_millis(30)).await;
        h.shutdown();
        timeout(Duration::from_secs(3), task)
            .await
            .map_err(|_| "session cleanup")?
            .map_err(|_| "HTTP script")?;
        o.requests += 2;
    }
    for status in [401, 403, 307, 503] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let h = setup(
            json!({"kind":"http","url":format!("http://{}/mcp",listener.local_addr().unwrap()),"bearer":true}),
            false,
        );
        let peer = connect(&h).map_err(|_| "scope")?;
        let serve = async {
            let (mut socket, _, _) = peer_request(&listener).await;
            peer_response(&mut socket, status, None, "", false).await;
            timeout(Duration::from_millis(100), listener.accept())
                .await
                .is_err()
        };
        let server = id("test");
        let (single, result) = tokio::join!(serve, h.connect(&server, peer, 1));
        o.check(
            result.is_err() && single,
            "auth, redirect or service failure cannot force fallback",
        )?;
    }
    Ok(())
}
