use antigem_acp::rpc::*;
use antigem_contract::Error;
use antigem_engine::budget::{Budget, Resources};
use serde_json::{Value, json};
use std::{cell::Cell, rc::Rc, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
#[derive(Default)]
struct Echo {
    calls: Cell<usize>,
    disconnected: Cell<bool>,
}
impl Handler for Echo {
    fn request(
        self: Rc<Self>,
        peer: Peer,
        _: Id,
        method: String,
        params: Value,
        stop: Stop,
    ) -> LocalTask<Answer> {
        self.calls.set(self.calls.get() + 1);
        Box::pin(async move {
            match method.as_str() {
                "echo" => Ok(params),
                "callback" => {
                    peer.ask("session/request_permission", params, &stop, 2000)
                        .await
                }
                "hang" => {
                    stop.stopped().await;
                    Err(Fault::CANCELLED)
                }
                "large" => Ok(json!({"value":"x".repeat(32768)})),
                _ => Err(Fault::METHOD),
            }
        })
    }
    fn notification(&self, _: &Peer, _: &str, _: Value) {}
    fn disconnect(&self) {
        self.disconnected.set(true)
    }
}
fn wire(id: Value, method: &str) -> String {
    format!(
        "{}\n",
        json!({"jsonrpc":"2.0","id":id,"method":method,"params":{"msg":"a 🌱"}})
    )
}
fn run(f: impl std::future::Future<Output = ()>) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    tokio::task::LocalSet::new().block_on(&rt, async {
        tokio::time::timeout(Duration::from_secs(8), f)
            .await
            .unwrap()
    })
}
#[test]
fn strict_frames() {
    assert!(matches!(
        parse(wire(json!(8), "echo").as_bytes()),
        Ok(Message::Call {
            id: Some(Id::Number(8)),
            ..
        })
    ));
    for data in [
        "x",
        "[]",
        "{}",
        "{\"jsonrpc\":\"2.0\",\"id\":true,\"method\":\"echo\"}",
        r#"{"jsonrpc":"2.0","id":3,"result":{},"error":{}}"#,
        r#"{"jsonrpc":"2.0","id":"id","params":{"priv":1,"priv":0},"method":"test"}"#,
    ] {
        assert!(parse(data.as_bytes()).is_err())
    }
    assert!(matches!(parse(&vec![0; LINE_LIMIT + 1]), Err(Fault::LIMIT)));
}
#[test]
fn fragments_oversize_late_responses_and_directions() {
    run(async {
        let (editor, server) = tokio::io::duplex(65536);
        let (rx, mut tx) = tokio::io::split(editor);
        let (from, send) = tokio::io::split(server);
        let mut lines = BufReader::new(rx).lines();
        let guard = Rc::new(Echo::default());
        let pool = Budget::new(Resources::default()).unwrap();
        let handle = start(from, send, guard.clone(), pool.clone(), 2000).unwrap();
        macro_rules! recv {
            () => {
                serde_json::from_str::<Value>(&lines.next_line().await.unwrap().unwrap()).unwrap()
            };
        }
        tx.write_all(b"bad\n").await.unwrap();
        assert_eq!(recv!()["error"]["code"], -32700);
        tx.write_all(&vec![b'x'; LINE_LIMIT + 1]).await.unwrap();
        tx.write_all(b"\n").await.unwrap();
        assert_eq!(recv!()["error"]["code"], -32012);
        for b in wire(json!("callback"), "callback").bytes() {
            tx.write_all(&[b]).await.unwrap()
        }
        let ask = recv!();
        assert_eq!(ask["method"], "session/request_permission");
        tx.write_all(wire(ask["id"].clone(), "echo").as_bytes())
            .await
            .unwrap();
        assert_eq!(recv!()["result"]["msg"], "a 🌱");
        tx.write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"$/cancel_request\",\"params\":{\"requestId\":\"callback\"}}\n").await.unwrap();
        let cancel = recv!();
        assert_eq!(cancel["params"]["requestId"], ask["id"]);
        assert_eq!(recv!()["error"]["code"], -32800);
        let reply = json!({"jsonrpc":"2.0","id":ask["id"],"result":{"accepted":true}});
        tx.write_all(format!("{reply}\n").as_bytes()).await.unwrap();
        tx.write_all(wire(json!(7), "echo").as_bytes())
            .await
            .unwrap();
        assert_eq!(recv!()["id"], 7);
        assert_eq!(handle.peer().pending_count(), 0);
        tx.shutdown().await.unwrap();
        handle.join().await.unwrap();
        assert!(guard.disconnected.get());
        assert_eq!(pool.stats().current, 0)
    })
}
#[test]
fn pending_cap_duplicate_and_eof() {
    run(async {
        let (editor, server) = tokio::io::duplex(4096);
        let (rx, mut tx) = tokio::io::split(editor);
        let (from, send) = tokio::io::split(server);
        let mut lines = BufReader::new(rx).lines();
        let guard = Rc::new(Echo::default());
        let pool = Budget::new(Resources::default()).unwrap();
        let handle = start(from, send, guard.clone(), pool.clone(), 1000).unwrap();
        for n in 0..PENDING {
            tx.write_all(wire(json!(n), "hang").as_bytes())
                .await
                .unwrap()
        }
        for (n, code) in [(1, -32600), (100, -32004)] {
            tx.write_all(wire(json!(n), "echo").as_bytes())
                .await
                .unwrap();
            let rejected: Value =
                serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(rejected["error"]["code"], code)
        }
        tx.write_all(wire(json!(40), "echo").trim_end().as_bytes())
            .await
            .unwrap();
        tx.shutdown().await.unwrap();
        assert_eq!(handle.join().await, Err(Error::Interrupted));
        assert_eq!(guard.calls.get(), PENDING);
        assert_eq!(pool.stats().current, 0)
    })
}
#[test]
fn blocked_writer_closes_and_releases() {
    run(async {
        let (mut editor, server) = tokio::io::duplex(256);
        let (from, send) = tokio::io::split(server);
        let pool = Budget::new(Resources::default()).unwrap();
        let handle = start(from, send, Rc::new(Echo::default()), pool.clone(), 25).unwrap();
        editor
            .write_all(wire(json!(1), "large").as_bytes())
            .await
            .unwrap();
        assert!(matches!(
            handle.join().await,
            Ok(()) | Err(Error::Timeout | Error::Interrupted)
        ));
        assert_eq!(pool.stats().current, 0)
    })
}
