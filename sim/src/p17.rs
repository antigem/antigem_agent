use super::*;
use crate::p16::Script;
use antigem_agent_mcp::{AUDIENCE, Consent, Decision, Grant, Review, Server, Ticket};
use antigem_agents::{Coordinator, State, native::Family, tools};
use antigem_contract::{ActorId, Error, ProfileId, RequestId, SessionId};
use antigem_engine::budget::Budget;
use antigem_providers::privacy::Privacy;
use antigem_store::Database;
use std::{cell::Cell, os::unix::fs::PermissionsExt, path::Path, rc::Rc, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, ReadHalf, WriteHalf};
fn id(s: &str) -> RequestId {
    RequestId::new(s).unwrap()
}
#[derive(Default)]
struct Operator {
    count: Cell<u16>,
    allow: Cell<bool>,
}
impl Consent for Operator {
    fn review(&self, item: Review) -> antigem_agent_mcp::DecisionFuture {
        assert!(matches!(item.method.as_str(), "agent_spawn" | "agent_send"));
        assert!(!item.preview.contains("agm1-"));
        self.count.set(self.count.get() + 1);
        let approved = self.allow.get();
        Box::pin(async move {
            if approved {
                Decision::Allow
            } else {
                Decision::Deny
            }
        })
    }
}
fn grant(c: &Coordinator, name: &str) -> Grant {
    Grant {
        principal: ActorId::new(name).unwrap(),
        profile: ProfileId::new("outside").unwrap(),
        host: c.owner().host.clone(),
        workspace: c.owner().workspace.clone(),
        parent: c.owner().root.clone(),
        methods: tools::NAMES.into_iter().map(str::to_owned).collect(),
        roles: BTreeSet::from([id("review")]),
        max_children: 2,
        limit_micros: Some(10),
        expires_ms: 800000,
        cancel_on_disconnect: false,
    }
}
fn issue(c: &Coordinator, grant: Grant, ui: Rc<Operator>) -> (Rc<Server>, Ticket) {
    Server::issue(c.clone(), grant, ui, Privacy::default(), 1000).unwrap()
}
struct Peer {
    driver: antigem_acp::rpc::Connection,
    reader: tokio::io::Lines<BufReader<ReadHalf<DuplexStream>>>,
    tx: WriteHalf<DuplexStream>,
    modern: bool,
    next: u64,
}
impl Peer {
    fn open(s: &Rc<Server>, key: &Ticket, modern: bool) -> Self {
        let access = s.authenticate(AUDIENCE, key.expose().as_bytes()).unwrap();
        let (a, b) = tokio::io::duplex(16384);
        let (input, output) = tokio::io::split(a);
        let driver = access.serve(input, output).unwrap();
        let (rx, tx) = tokio::io::split(b);
        Self {
            driver,
            reader: BufReader::new(rx).lines(),
            tx,
            modern,
            next: 0,
        }
    }
    async fn write(&mut self, m: Value) {
        let mut bytes = serde_json::to_vec(&m).unwrap();
        bytes.push(b'\n');
        for part in bytes.chunks(13) {
            self.tx.write_all(part).await.unwrap()
        }
    }
    async fn receive(&mut self, id: u64) -> Value {
        let line = self.reader.next_line().await.unwrap().unwrap();
        assert!(
            !line.contains("agm1-")
                && !line.contains("native-private-5513")
                && !line.contains("local-owner")
        );
        let packet: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(packet["id"], id);
        assert_eq!(packet["jsonrpc"], "2.0");
        if packet.get("result").is_some() {
            assert_eq!(packet["result"]["resultType"] == "complete", self.modern)
        }
        packet
    }
    async fn start(&mut self, method: &str, mut p: Value) -> u64 {
        self.next += 1;
        if self.modern {
            p["_meta"] = json!({"io.modelcontextprotocol/protocolVersion":"2026-07-28",
                "io.modelcontextprotocol/clientInfo":{"name":"script","version":"1"},"io.modelcontextprotocol/clientCapabilities":{}})
        }
        self.write(json!({"jsonrpc":"2.0","method":method,"params":p,"id":self.next}))
            .await;
        self.next
    }
    async fn rpc(&mut self, method: &str, p: Value) -> Value {
        let n = self.start(method, p).await;
        self.receive(n).await
    }
    async fn init(&mut self) {
        if self.modern {
            let hello = self.rpc("server/discover", json!({})).await;
            assert_eq!(hello["result"]["supportedVersions"], json!(["2026-07-28"]));
        } else {
            let hello=self.rpc("initialize",json!({"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"legacy","version":"1"}})).await;
            assert_eq!(hello["result"]["protocolVersion"], "2025-11-25");
            self.write(json!({"jsonrpc":"2.0","method":"notifications/initialized","params":{}}))
                .await;
        }
    }
    async fn tool(&mut self, name: &str, args: Value) -> Value {
        let result = self
            .rpc("tools/call", json!({"name":name,"arguments":args}))
            .await;
        assert_eq!(result["result"]["isError"], false);
        let data = result["result"]["structuredContent"]["value"].clone();
        let portable: Value =
            serde_json::from_str(result["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(data, portable);
        data
    }
    async fn denied(&mut self, name: &str, args: Value) {
        let result = self
            .rpc("tools/call", json!({"name":name,"arguments":args}))
            .await;
        assert!(result["result"]["isError"] == true || result.get("error").is_some())
    }
    async fn close(mut self) {
        self.tx.shutdown().await.unwrap();
        self.driver.join().await.unwrap()
    }
}
fn task(key: &str) -> Value {
    json!({"role":"review","text":"focused check","nonce":key})
}
fn wait(id: &Value) -> Value {
    json!({"children":[id["child"]],"mode":"all","timeout_ms":15000})
}
pub(super) fn run(case: &Case, seed: u64, root: &Path, o: &mut Observed) -> Check {
    let state = root.join("vault");
    fs::set_permissions(&state, fs::Permissions::from_mode(0o700)).unwrap();
    let before = Budget::process().stats().current;
    {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        tokio::task::LocalSet::new().block_on(&rt, async {
            let db = Database::open(&state, Budget::process()).unwrap();
            tokio::time::timeout(Duration::from_secs(30), exercise(&case.id, seed, &db, o))
                .await
                .map_err(|_| "MCP timeout".to_string())??;
            db.integrity().map_err(|_| "MCP integrity".to_string())
        })?;
    }
    o.check(
        Budget::process().stats().current == before,
        "MCP connections and waits released",
    )
}
async fn exercise(name: &str, seed: u64, db: &Database, o: &mut Observed) -> Check {
    let (c, router, host) = crate::p16::ready(db, Family::Codex, Script::Normal, 0);
    let ui = Rc::new(Operator::default());
    ui.allow.set(true);
    let grant_a = grant(&c, "one");
    let (server, key) = issue(&c, grant_a.clone(), ui.clone());
    let mut a = Peer::open(&server, &key, true);
    a.init().await;
    match name {
        "agent-mcp-scope" => {
            assert!(matches!(
                server.authenticate("other", key.expose().as_bytes()),
                Err(Error::Authentication)
            ));
            assert!(server.authenticate(AUDIENCE, b"not the grant").is_err());
            assert!(matches!(
                server.authenticate(AUDIENCE, key.expose().as_bytes()),
                Err(Error::Busy)
            ));
            let mut invalid = grant_a.clone();
            invalid.parent = antigem_contract::RunId::new("wrong").unwrap();
            assert!(
                Server::issue(c.clone(), invalid, ui.clone(), Privacy::default(), 1000).is_err()
            );
            let mut recursive = grant_a.clone();
            recursive.profile = ProfileId::new("native").unwrap();
            assert!(
                Server::issue(c.clone(), recursive, ui.clone(), Privacy::default(), 1000).is_err()
            );
            let mut access = grant(&c, "two");
            access.methods.remove("agent_send");
            let (second, token) = issue(&c, access, ui.clone());
            let mut b = Peer::open(&second, &token, false);
            assert!(b.rpc("tools/list", json!({})).await.get("error").is_some());
            b.init().await;
            let list = b.rpc("tools/list", json!({})).await;
            assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 6);
            assert!(!list.to_string().contains("agent_send"));
            let roles = b.tool("agents_list", json!({})).await;
            assert_eq!(roles[0]["id"], "review");
            a.denied("agent_approve", json!({})).await;
            for (field, value) in [
                ("actor", json!("owner")),
                ("parent", json!("tree-0")),
                ("children", json!(["review"])),
                ("text", json!(key.expose())),
            ] {
                let mut p = task("bad");
                p[field] = value;
                a.denied("agent_spawn", p).await
            }
            ui.allow.set(false);
            a.denied("agent_spawn", task("refused")).await;
            assert!(c.statuses().unwrap().is_empty());
            ui.allow.set(true);
            let first = a.tool("agent_spawn", task("one")).await;
            let second_id = b.tool("agent_spawn", task("one")).await;
            assert_ne!(first, second_id);
            for method in ["agent_status", "agent_result", "agent_cancel"] {
                let mut args = first.clone();
                if method == "agent_cancel" {
                    args["nonce"] = json!("deny")
                }
                b.denied(method, args).await;
            }
            b.denied("agent_wait", wait(&first)).await;
            b.denied(
                "agent_send",
                json!({"child":second_id["child"],"text":"new","nonce":"send"}),
            )
            .await;
            for (peer, child) in [(&mut a, first), (&mut b, second_id)] {
                let p = json!({"child":child["child"],"nonce":"stop"});
                let stop = peer.tool("agent_cancel", p.clone()).await;
                assert_eq!(stop, peer.tool("agent_cancel", p).await);
            }
            b.close().await;
            o.check(c.outstanding().unwrap()==0&&host.sends.get()==0,"two protocol eras, unforgeable caller and parent, denied recursion and isolated cancellation")?;
        }
        "agent-mcp-lost" => {
            let mut ready = c.wakeups();
            ready.borrow_and_update();
            a.start(
                "tools/call",
                json!({"name":"agent_spawn","arguments":task("lost")}),
            )
            .await;
            ready.changed().await.unwrap();
            a.close().await;
            a = Peer::open(&server, &key, true);
            a.init().await;
            let child = a.tool("agent_spawn", task("lost")).await;
            let mut conflict = task("lost");
            conflict["text"] = "changed".into();
            a.denied("agent_spawn", conflict).await;
            assert_eq!(ui.count.get(), 1);
            let result = a.tool("agent_wait", wait(&child));
            let (r, _, status) = tokio::join!(
                c.drain(router, 5000),
                crate::p16::approvals(&c, Script::Normal),
                result
            );
            r.unwrap();
            assert_eq!(status[0]["state"], "finished");
            let answer = a.tool("agent_result", child).await;
            o.check(
                answer["summary"] == "focused result [redacted]"
                    && host.sends.get() == 1
                    && answer.get("artifacts").is_none()
                    && c.statuses().unwrap().len() == 1,
                "lost spawn response returns one child and one restricted report",
            )?;
        }
        "agent-mcp-parity" => {
            let direct = c
                .client(
                    ActorId::new("direct").unwrap(),
                    grant_a.roles.clone(),
                    800000,
                    false,
                )
                .unwrap();
            let first = a.tool("agent_spawn", task("tool")).await;
            let (r, _) = tokio::join!(
                c.drain(router.clone(), 5000),
                crate::p16::approvals(&c, Script::Normal)
            );
            r.unwrap();
            let report = a.tool("agent_result", first.clone()).await;
            let op = tools::Operation::parse("agent_spawn", &task("direct")).unwrap();
            let review = direct.prepare(op, 6000).unwrap();
            assert_eq!(
                review
                    .assignment()
                    .unwrap()
                    .resolution
                    .selected
                    .as_ref()
                    .unwrap()
                    .target,
                id("native")
            );
            let receipt: Value =
                serde_json::from_str(&review.execute(&c, None, 6001).await.unwrap()).unwrap();
            let (r, _) = tokio::join!(
                c.drain(router, 6100),
                crate::p16::approvals(&c, Script::Normal)
            );
            r.unwrap();
            let child = SessionId::new(receipt["child"].as_str().unwrap()).unwrap();
            let local = direct.result(&child, 10000).unwrap();
            assert!(
                direct
                    .result(
                        &SessionId::new(first["child"].as_str().unwrap()).unwrap(),
                        10000
                    )
                    .is_err()
            );
            a.denied("agent_result", json!({"child":child})).await;
            assert_eq!(host.votes.borrow()[..3], host.votes.borrow()[3..]);
            o.check(report["summary"]==local.findings.summary&&report["usage"]==json!(local.usage)&&host.sends.get()==2&&local.usage.uploads==1,
                "direct and MCP routes agree on one grant, two denials, charge and output restrictions")?;
        }
        "agent-mcp-cancel" => {
            let child = a.tool("agent_spawn", task("wait")).await;
            let request = a
                .start(
                    "tools/call",
                    json!({"name":"agent_wait","arguments":wait(&child)}),
                )
                .await;
            a.write(json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":request}})).await;
            assert_eq!(a.receive(request).await["error"]["code"], -32800);
            assert_eq!(
                a.tool("agent_status", child.clone()).await["state"],
                "queued"
            );
            let send = json!({"child":child["child"],"text":"note","nonce":"mail"});
            assert_eq!(
                a.tool("agent_send", send.clone()).await,
                a.tool("agent_send", send).await
            );
            assert_eq!(ui.count.get(), 2);
            a.close().await;
            let mut short = grant_a.clone();
            short.cancel_on_disconnect = true;
            let (bound, credential) = issue(&c, short, ui.clone());
            a = Peer::open(&bound, &credential, false);
            a.init().await;
            a.start("tools/call",json!({"name":"agent_wait","arguments":wait(&child),"_meta":{"progressToken":"wait"}})).await;
            let progress: Value =
                serde_json::from_str(&a.reader.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(progress["method"], "notifications/progress");
            assert_eq!(progress["params"]["progressToken"], "wait");
            a.close().await;
            assert_eq!(c.statuses().unwrap()[0].state, State::Finished);
            server.revoke();
            assert!(
                server
                    .authenticate(AUDIENCE, key.expose().as_bytes())
                    .is_err()
            );
            let direct = c.operator().unwrap();
            assert_eq!(direct.list(6000).unwrap().len(), 1);
            tokio::time::pause();
            let mut short = grant(&c, "short");
            short.expires_ms = 1050;
            let (timed, credential) = issue(&c, short, ui);
            a = Peer::open(&timed, &credential, true);
            a.init().await;
            tokio::time::advance(Duration::from_millis(51)).await;
            assert!(matches!(
                timed.authenticate(AUDIENCE, credential.expose().as_bytes()),
                Err(Error::Expired)
            ));
            tokio::time::resume();
            o.check(
                host.sends.get() == 0,
                "cancel wait separately, disconnect policy, expiry and independent direct access",
            )?;
        }
        "agent-mcp-budget" => {
            let (other, token) = issue(&c, grant_a, ui);
            let mut b = Peer::open(&other, &token, false);
            b.init().await;
            let left = a.rpc(
                "tools/call",
                json!({"name":"agent_spawn","arguments":task("left")}),
            );
            let right = b.rpc(
                "tools/call",
                json!({"name":"agent_spawn","arguments":task("right")}),
            );
            let (left, right) = if seed % 2 == 0 {
                tokio::join!(biased;left,right)
            } else {
                let (r, l) = tokio::join!(biased;right,left);
                (l, r)
            };
            let count = [left, right]
                .iter()
                .filter(|m| m["result"]["isError"] == false)
                .count();
            o.check(count==1&&c.totals().unwrap().all.reserved==10&&c.statuses().unwrap().len()==1,"same principal races across two authenticated transports, one atomic budget winner")?;
            b.close().await;
        }
        _ => return Err("unknown agent MCP scenario".into()),
    }
    a.close().await;
    o.requests = host.sends.get().into();
    o.check(
        c.totals()
            .unwrap()
            .categories
            .get(&antigem_agents::Category::Main)
            .is_none_or(|u| u.requests == 0),
        "zero parent model requests",
    )
}
