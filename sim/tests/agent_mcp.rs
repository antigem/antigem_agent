//! Production P09 MCP client and P17 authenticated server connected by a
//! byte stream. The relay implements only the transport, not either codec.
#![cfg(unix)]
use antigem_agent_mcp::{AUDIENCE, Consent, Decision, DecisionFuture, Grant, Review, Server};
use antigem_agents::{Coordinator, Owner, Support};
use antigem_contract::*;
use antigem_engine::{Call, budget::Budget};
use antigem_mcp::{
    catalog::Hub,
    protocol::{Era, Listener, Packet, Peer, Pending, Reply, Session},
};
use antigem_providers::{editor::Dialect, privacy::Privacy};
use antigem_store::Database;
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    os::unix::fs::PermissionsExt,
    rc::Rc,
    sync::Arc,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream},
    sync::Mutex,
};
struct Relay(Mutex<BufReader<DuplexStream>>);
impl Peer for Relay {
    fn request(&self, packet: Packet) -> Pending<'_, Reply> {
        Box::pin(async move {
            let mut stream = self.0.lock().await;
            packet.before_send()?;
            stream.get_mut().write_all(&packet.body).await.unwrap();
            stream.get_mut().write_all(b"\n").await.unwrap();
            if packet.id.is_none() {
                return Ok(Reply {
                    status: 202,
                    data: vec![],
                });
            }
            let mut data = vec![];
            stream.read_until(b'\n', &mut data).await.unwrap();
            assert!(data.len() < MAX_MESSAGE);
            Ok(Reply { status: 200, data })
        })
    }
    fn listen(&self, _: Packet, _: Listener) -> Pending<'_, ()> {
        Box::pin(async { Err(Error::Unsupported) })
    }
    fn cancel(&self, _: Era, _: u64) {}
    fn shutdown(&self) {}
}
struct Host;
impl Consent for Host {
    fn review(&self, item: Review) -> DecisionFuture {
        assert_eq!(item.method, "agent_spawn");
        assert!(item.preview.contains("small assignment"));
        Box::pin(async { Decision::Allow })
    }
}
fn key(value: &str) -> RequestId {
    RequestId::new(value).unwrap()
}
#[test]
fn discover_and_delegate_with_both_pinned_codecs() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let check = async {
        for version in ["modern", "legacy"] {
            let temp = tempfile::tempdir().unwrap();
            std::fs::set_permissions(temp.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
            let db = Database::open(temp.path(), Budget::process()).unwrap();
            let owner = Owner {
                actor: ActorId::new("operator").unwrap(),
                root: RunId::new("tree").unwrap(),
                host: HostId::new("host").unwrap(),
                workspace: WorkspaceId::new("sandbox").unwrap(),
                session: None,
                source: None,
            };
            let cfg=serde_json::from_value(json!({"revision":1,"targets":{"one":{"host":"host",
                "backend":{"kind":"peer","protocol":"native","profile":"reviewer","revision":1,"provider":"test","account":"fixture","model":"small","estimate_micros":10}}},
                "roles":{"review":{"invocation":"ask","name":"Review","targets":["one"],"select":{"mode":"pinned","target":"one"}}}})).unwrap();
            let c = Coordinator::open(
                &db,
                owner.clone(),
                cfg,
                BTreeMap::from([(key("one"), Support::local(owner.workspace.clone()))]),
                Privacy::default(),
                10,
            )
            .unwrap();
            let recording: serde_json::Value =
                serde_json::from_str(include_str!("../../examples/replay.json")).unwrap();
            let caller = Session {
                actor: ActorId::new("caller").unwrap(),
                binding: serde_json::from_value(recording["binding"].clone()).unwrap(),
                auth_generation: 1,
            };
            let grant = Grant {
                principal: caller.actor.clone(),
                profile: caller.binding.profile.clone(),
                parent: owner.root,
                host: owner.host,
                workspace: owner.workspace,
                roles: BTreeSet::from([key("review")]),
                methods: antigem_agents::tools::NAMES
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
                max_children: 1,
                limit_micros: Some(10),
                expires_ms: 90000,
                cancel_on_disconnect: true,
            };
            let (server, ticket) =
                Server::issue(c.clone(), grant, Rc::new(Host), Privacy::default(), 11).unwrap();
            let access = server
                .authenticate(AUDIENCE, ticket.expose().as_bytes())
                .unwrap();
            let (peer, svc) = tokio::io::duplex(8192);
            let (rx, tx) = tokio::io::split(svc);
            let connection = access.serve(rx, tx).unwrap();
            let hub = Hub::new(
                caller.clone(),
                Privacy::default(),
                db.budget(),
                key("connection"),
            )
            .unwrap();
            let spec=serde_json::from_value(json!({"id":"delegation","label":"Scoped delegation","endpoint":{"kind":"host","service":"inprocess"},
              "protocol":version,"connect":"eager","exposure":"eager","grants":{"tools":{"agent_spawn":{"effect":"write","alias":"mcp_spawn"},"agents_list":{"effect":"read","alias":"mcp_roles"}}}})).unwrap();
            hub.add(spec).unwrap();
            let diff = hub
                .connect(
                    &key("delegation"),
                    Arc::new(Relay(Mutex::new(BufReader::new(peer)))),
                    1,
                )
                .await
                .unwrap();
            assert_eq!(diff.added, 2);
            let surface = hub
                .surface(&caller, Dialect::ChatCompletions, &Default::default())
                .unwrap();
            assert!(!surface.handles("agent_cancel"));
            for (tool, args, expected) in [
                ("mcp_roles", json!({}), "review"),
                (
                    "mcp_spawn",
                    json!({"role":"review","text":"small assignment","nonce":"single"}),
                    "child-",
                ),
            ] {
                let call = Call {
                    id: CallId::new(tool).unwrap(),
                    name: tool.into(),
                    arguments: args,
                };
                let intent = hub.review(&caller, &surface, &call).unwrap();
                let stamp = intent.authorization();
                let output = hub
                    .invoke(intent.approve(&caller, &call, &stamp).unwrap())
                    .await
                    .unwrap();
                assert!(!output.error && output.text().unwrap().contains(expected));
            }
            assert_eq!(c.outstanding().unwrap(), 1);
            hub.shutdown();
            server.revoke();
            connection.join().await.unwrap();
            assert_eq!(c.outstanding().unwrap(), 0);
        }
    };
    tokio::task::LocalSet::new().block_on(&rt, check);
}
