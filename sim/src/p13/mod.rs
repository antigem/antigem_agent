use super::*;
use antigem_acp::agent::{Agent, Config, Files};
use antigem_engine::budget::Budget;
use antigem_store::Database;
use std::{os::unix::fs::PermissionsExt, path::Path, rc::Rc, time::Duration};
use tokio::{
    io::{
        AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, DuplexStream, ReadHalf, WriteHalf,
    },
    net::{TcpListener, TcpStream},
    task::LocalSet,
};
mod races;
mod scenarios;
mod services;
const SECRET: &str = "test-credential-483840";
const SIDE: &str = "private-side-020584";
struct Editor {
    rx: tokio::io::Lines<BufReader<ReadHalf<DuplexStream>>>,
    tx: WriteHalf<DuplexStream>,
    driver: antigem_acp::rpc::Connection,
    project: PathBuf,
    next: u64,
    grant: bool,
    tool_grant: bool,
    permissions: usize,
    updates: Vec<Value>,
    events: usize,
    fragment: usize,
    callbacks: std::collections::VecDeque<(&'static str, Value)>,
    received: Vec<Value>,
}
fn base(url: &str) -> Value {
    let mut profile: Value =
        serde_json::from_str(include_str!("../../../examples/blank.json")).unwrap();
    profile["endpoint"] = json!(url);
    profile["preset"] = "coding".into();
    profile["credential"] = Value::Null;
    json!({"id":"fixture","default_model":"base","models":{"base":{"name":"Direct","profile":profile}},
       "services":{"fork":true,"delete":true,"inspector":true,"side":true,"agent_control":true}})
}
impl Editor {
    fn host(root: &Path, config: Value) -> Rc<Agent> {
        let options: Config = serde_json::from_value(config).expect("ACP configuration");
        let state = root.join("vault");
        fs::set_permissions(&state, fs::Permissions::from_mode(0o700)).unwrap();
        let db = Database::open(&state, Budget::process()).unwrap();
        let project = root.join("workspace");
        Agent::new(
            options,
            project.clone(),
            state.clone(),
            db,
            Rc::new(Files(state)),
        )
        .unwrap()
    }
    fn new(root: &Path, config: Value, seed: u64) -> Self {
        let project = root.join("workspace");
        let agent = Self::host(root, config);
        let (input, server) = tokio::io::duplex(8192);
        let (from, send) = tokio::io::split(server);
        let driver = agent.clone().connection(from, send).unwrap();
        assert!(matches!(
            agent.connection(tokio::io::empty(), tokio::io::sink()),
            Err(antigem_contract::Error::Busy)
        ));
        let (rx, tx) = tokio::io::split(input);
        Self {
            rx: BufReader::new(rx).lines(),
            tx,
            driver,
            project,
            next: 0,
            grant: true,
            tool_grant: true,
            permissions: 0,
            updates: vec![],
            events: 0,
            callbacks: Default::default(),
            received: vec![],
            fragment: (seed % 67 + 1) as usize,
        }
    }
    async fn send(&mut self, packet: Value) {
        let mut data = serde_json::to_vec(&packet).unwrap();
        data.push(b'\n');
        for block in data.chunks(self.fragment) {
            self.tx.write_all(block).await.unwrap()
        }
    }
    async fn start(&mut self, method: &str, params: Value) -> u64 {
        self.next += 1;
        self.send(json!({"jsonrpc":"2.0","id":self.next,"method":method,"params":params}))
            .await;
        self.next
    }
    async fn read(&mut self) -> Value {
        let raw = self
            .rx
            .next_line()
            .await
            .unwrap()
            .expect("editor connection");
        assert!(!raw.contains(SECRET) && !raw.contains(crate::p09::KEY) && raw.len() < 2 << 20);
        let packet: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(packet["jsonrpc"], "2.0");
        packet
    }
    async fn permission(&mut self, p: &Value, allowed: bool) {
        assert_eq!(p["method"], "session/request_permission");
        let wanted = if allowed { "allow_once" } else { "reject_once" };
        let choice = p["params"]["options"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["kind"] == wanted)
            .unwrap();
        self.permissions += 1;
        self.send(json!({"jsonrpc":"2.0","id":p["id"],"result":{"outcome":{"outcome":"selected","optionId":choice["optionId"]}}})).await
    }
    async fn wait(&mut self, id: u64) -> Value {
        loop {
            let msg = self.read().await;
            if msg["id"] == id {
                return msg;
            }
            match msg["method"].as_str() {
                Some("session/update") => {
                    assert!(!msg.to_string().contains(SIDE));
                    self.events += 1;
                    if self.updates.len() < 32 {
                        self.updates.push(msg["params"]["update"].clone())
                    }
                }
                Some("session/request_permission") => {
                    let allow = if msg["params"]["toolCall"]["title"] == "apply_patch" {
                        self.tool_grant
                    } else {
                        self.grant
                    };
                    self.permission(&msg, allow).await
                }
                Some("auth/status_update" | "$/cancel_request" | "_antigem/agents/update") => {}
                Some(method) if !self.callbacks.is_empty() => {
                    let (expected, result) = self.callbacks.pop_front().unwrap();
                    assert_eq!(method, expected);
                    assert!(msg["id"].is_string());
                    self.send(json!({"jsonrpc":"2.0","id":msg["id"],"result":result}))
                        .await;
                    self.received.push(msg);
                }
                _ => panic!("unexpected editor frame"),
            }
        }
    }
    async fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.start(method, params).await;
        let mut response = self.wait(id).await;
        assert!(
            response.get("error").is_none(),
            "{method} code {}",
            response["error"]["code"]
        );
        response["result"].take()
    }
    async fn reject(&mut self, method: &str, params: Value, code: i32) {
        let id = self.start(method, params).await;
        assert_eq!(self.wait(id).await["error"]["code"], code, "{method}")
    }
    async fn init(&mut self, caps: Value) -> Value {
        self.request(
            "initialize",
            json!({"protocolVersion":1,"clientCapabilities":caps}),
        )
        .await
    }
    fn location(&self) -> Value {
        json!({"cwd":self.project,"mcpServers":[]})
    }
    async fn create(&mut self) -> String {
        self.request("session/new", self.location()).await["sessionId"]
            .as_str()
            .unwrap()
            .to_owned()
    }
    async fn prompt(&mut self, id: &str, text: &str) -> String {
        self.request("session/prompt", payload(id, text)).await["stopReason"]
            .as_str()
            .unwrap()
            .to_owned()
    }
    async fn shutdown(mut self) {
        assert!(self.callbacks.is_empty());
        self.tx.shutdown().await.unwrap();
        self.driver.join().await.unwrap()
    }
}
fn payload(id: &str, text: &str) -> Value {
    json!({"sessionId":id,"prompt":[{"type":"text","text":text}]})
}
pub(super) async fn next(listener: &TcpListener, authenticated: bool) -> (TcpStream, Value) {
    let (mut s, addr) = listener.accept().await.unwrap();
    assert!(addr.ip().is_loopback());
    let mut head = vec![];
    while !head.ends_with(b"\r\n\r\n") {
        head.push(s.read_u8().await.unwrap());
        assert!(head.len() < 8192)
    }
    let head = String::from_utf8(head).unwrap();
    assert!(head.starts_with("POST /chat "));
    let credentials = head.lines().find_map(|l| l.strip_prefix("authorization: "));
    if authenticated {
        assert!(credentials.is_some_and(|v| v == format!("Bearer {SECRET}")))
    } else {
        assert!(credentials.is_none())
    }
    let n: usize = head
        .lines()
        .find_map(|l| l.strip_prefix("content-length: "))
        .unwrap()
        .parse()
        .unwrap();
    assert!(n <= 262144);
    let mut raw = vec![0; n];
    s.read_exact(&mut raw).await.unwrap();
    assert!(!String::from_utf8_lossy(&raw).contains(SECRET));
    (s, serde_json::from_slice(&raw).unwrap())
}
pub(super) async fn reply(s: &mut TcpStream, v: Value) {
    let data = v.to_string();
    let body = format!(
        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\nContent-Type: application/json\r\n\r\n{data}",
        data.len()
    );
    for chunk in body.as_bytes().chunks(17) {
        s.write_all(chunk).await.unwrap()
    }
}
pub(super) fn say(s: &str) -> Value {
    json!({"choices":[{"message":{"role":"assistant","content":s},"finish_reason":"stop"}]})
}
fn tool(name: &str, id: &str, args: Value) -> Value {
    json!({"choices":[{"message":{"role":"assistant","tool_calls":[{"id":id,"type":"function","function":{"name":name,"arguments":args.to_string()}}]},"finish_reason":"tool_calls"}]})
}

pub(super) fn run(case: &Case, seed: u64, root: &Path, o: &mut Observed) -> Check {
    let before = Budget::process().stats().current;
    let result = {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        LocalSet::new().block_on(&rt, async {
            let peer = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let config = base(&format!("http://{}/chat", peer.local_addr().unwrap()));
            let job = scenarios::drive(&case.id, root, seed, config, peer, o);
            tokio::time::timeout(Duration::from_secs(30), job)
                .await
                .map_err(|_| "ACP deadline")?
        })
    };
    result?;
    o.check(
        Budget::process().stats().current == before,
        "editor streams, requests and session leases released",
    )
}
