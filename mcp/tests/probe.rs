use antigem_contract::*;
use antigem_mcp::{protocol::*, *};
use antigem_providers::privacy::Privacy;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

struct Fake {
    reply: Result<(u16, Value)>,
    requests: Mutex<Vec<String>>,
    legacy: bool,
}
impl Peer for Fake {
    fn request(&self, p: Packet) -> Pending<'_, Reply> {
        Box::pin(async move {
            p.before_send()?;
            assert_eq!(p.before_send(), Err(Error::RequestConflict));
            self.requests.lock().unwrap().push(p.method.clone());
            let msg: Value = decode(&p.body)?;
            assert_eq!(msg["method"], p.method);
            match p.method.as_str() {
                "server/discover" => {
                    let meta = &msg["params"]["_meta"];
                    assert_eq!(
                        meta["io.modelcontextprotocol/protocolVersion"],
                        "2026-07-28"
                    );
                    assert_eq!(
                        meta["io.modelcontextprotocol/clientCapabilities"],
                        json!({})
                    );
                    assert!(meta["io.modelcontextprotocol/clientInfo"]["name"].is_string());
                    if !p.headers.is_empty() {
                        assert_eq!(p.headers["mcp-method"], "server/discover");
                        assert_eq!(p.headers["mcp-protocol-version"], "2026-07-28");
                    }
                    let (status, data) = self.reply.clone()?;
                    Ok(Reply {
                        status,
                        data: encode(&data)?,
                    })
                }
                "initialize" if self.legacy => {
                    assert_eq!(msg["params"]["protocolVersion"], "2025-11-25");
                    assert!(msg["params"].get("_meta").is_none());
                    Reply::ok(
                        json!({"jsonrpc":"2.0","id":p.id,"result":{"protocolVersion":"2025-11-25","serverInfo":{"name":"fixture","version":"1"},"capabilities":{"tools":{}}}}),
                    )
                }
                "notifications/initialized" if self.legacy => {
                    assert!(p.id.is_none());
                    Ok(Reply {
                        status: 202,
                        data: vec![],
                    })
                }
                _ => Err(Error::Denied),
            }
        })
    }
    fn listen(&self, _: Packet, _: Listener) -> Pending<'_, ()> {
        Box::pin(async { Err(Error::Unsupported) })
    }
    fn cancel(&self, _: Era, _: u64) {}
    fn shutdown(&self) {}
}
fn session() -> Session {
    let b: Value = serde_json::from_str(include_str!("../../examples/replay.json")).unwrap();
    Session {
        actor: ActorId::new("user").unwrap(),
        binding: serde_json::from_value(b["binding"].clone()).unwrap(),
        auth_generation: 1,
    }
}
async fn run(http: bool, reply: Result<(u16, Value)>, expect: Result<Era>) {
    let endpoint = if http {
        json!({"kind":"http","url":"https://fixture.invalid/mcp"})
    } else {
        json!({"kind":"host","service":"injected"})
    };
    let server: Server = serde_json::from_value(
        json!({"id":"local","label":"Synthetic","connect":"eager","endpoint":endpoint}),
    )
    .unwrap();
    let fake = Arc::new(Fake {
        reply,
        requests: Mutex::default(),
        legacy: expect == Ok(Era::Legacy),
    });
    let result = Link::open(
        Arc::new(server),
        session(),
        fake.clone(),
        Privacy::default(),
    )
    .await;
    assert_eq!(result.as_ref().map(Link::era).map_err(|e| *e), expect);
    let sent = fake.requests.lock().unwrap();
    if expect == Ok(Era::Legacy) {
        assert_eq!(
            *sent,
            ["server/discover", "initialize", "notifications/initialized"]
        )
    } else {
        assert_eq!(*sent, ["server/discover"])
    }
}
fn error(code: i64) -> Value {
    json!({"jsonrpc":"2.0","id":1,"error":{"code":code,"message":"denied"}})
}
#[tokio::test]
async fn handshake_rules_are_transport_specific() {
    for http in [false, true] {
        run(http,Ok((200,json!({"jsonrpc":"2.0","id":1,"result":{"resultType":"complete","supportedVersions":["2026-07-28"],"capabilities":{"tools":{}}}}))),Ok(Era::Modern)).await;
        for code in [-32601, -32602, -32001] {
            run(
                http,
                Ok((if http { 400 } else { 200 }, error(code))),
                Ok(Era::Legacy),
            )
            .await;
        }
        run(
            http,
            Ok((400, error(-32022))),
            Err(Error::IncompatibleVersion),
        )
        .await;
        for code in [-32020, -32021] {
            run(http, Ok((400, error(code))), Err(Error::Unsupported)).await;
        }
        run(http, Err(Error::Authentication), Err(Error::Authentication)).await;
        run(http, Err(Error::Unavailable), Err(Error::Unavailable)).await;
        run(
            http,
            Err(Error::Timeout),
            if http {
                Err(Error::Timeout)
            } else {
                Ok(Era::Legacy)
            },
        )
        .await;
        run(
            http,
            Ok((200, json!({"jsonrpc":"2.0","id":2,"result":{}}))),
            Err(Error::Protocol),
        )
        .await;
    }
    for (status, expected) in [
        (401, Error::Authentication),
        (403, Error::Authentication),
        (404, Error::Protocol),
        (429, Error::RateLimited),
        (503, Error::Unavailable),
    ] {
        run(true, Ok((status, error(-32601))), Err(expected)).await;
    }
}
#[tokio::test]
async fn change_is_observed_by_old_waiters() {
    let s = Signal::default();
    let old = s.epoch();
    let wait = s.changed(old);
    s.invalidate();
    wait.await;
    assert_eq!(s.check(old), Err(Error::RevisionConflict));
    let current = s.epoch();
    s.close();
    assert_eq!(s.check(current), Err(Error::Unavailable));
}
