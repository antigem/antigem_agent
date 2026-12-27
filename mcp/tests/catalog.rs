use antigem_contract::*;
use antigem_engine::{
    Call,
    budget::{Budget, Resources},
};
use antigem_mcp::{catalog::*, protocol::*, *};
use antigem_providers::{editor::Dialect, privacy::Privacy};
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};
use tokio::sync::Notify;
fn id(s: &str) -> RequestId {
    RequestId::new(s).unwrap()
}
fn principal() -> Session {
    let v: Value = serde_json::from_str(include_str!("../../examples/replay.json")).unwrap();
    Session {
        actor: ActorId::new("user").unwrap(),
        binding: serde_json::from_value(v["binding"].clone()).unwrap(),
        auth_generation: 1,
    }
}
fn server() -> Server {
    serde_json::from_value(json!({"id":"notes","label":"Team Notes","connect":"lazy","exposure":"portable","notifications":true,
        "endpoint":{"kind":"http","url":"https://fixture.invalid/mcp"},
        "grants":{"tools":{"find":{"effect":"read","headers":["Region"],"restrict":{"channel":"private"}},"broken":{},"cycle":{}},
        "prompts":["explain"],"resources":["note://local"]}})).unwrap()
}
fn hub() -> Hub {
    let instance = Hub::new(
        principal(),
        Privacy::default(),
        Budget::new(Resources::default()).unwrap(),
        id("salt"),
    )
    .unwrap();
    instance.add(server()).unwrap();
    instance
}
#[derive(Default)]
struct Script {
    listener: Mutex<Option<Listener>>,
    calls: AtomicUsize,
    mode: AtomicUsize,
    offered: Notify,
    release: Notify,
}
impl Script {
    fn notify(&self) {
        let mut guard = self.listener.lock().unwrap();
        let listener = guard.as_mut().unwrap();
        listener.receive(&json!({"jsonrpc":"2.0","method":"notifications/tools/list_changed","params":{"_meta":{"io.modelcontextprotocol/subscriptionId":listener.id}}})).unwrap()
    }
}
impl Peer for Script {
    fn request(&self, p: Packet) -> Pending<'_, Reply> {
        Box::pin(async move {
            let mode = self.mode.load(Ordering::Acquire);
            if p.method == "tools/call" && mode == 4 {
                self.offered.notify_one();
                self.release.notified().await;
            }
            p.before_send()?;
            let body: Value = decode(&p.body)?;
            let mut result = match p.method.as_str() {
                "server/discover" => {
                    json!({"supportedVersions":["2026-07-28"],"capabilities":{"tools":{"listChanged":true},"resources":{},"prompts":{}}})
                }
                "tools/list" if body["params"].get("cursor").is_none() => json!({"tools":[
                    {"name":"secret-undeclared","inputSchema":{"type":"object"}},
                    {"name":"cycle","inputSchema":{"type":"object","$defs":{"loop":{"$ref":"#/$defs/loop"}}}},
                    {"name":"broken","inputSchema":{"type":"object","properties":{"a":{"type":"string","x-mcp-header":"x"},"b":{"type":"string","x-mcp-header":"X"}}}},
                    {"name":"find","description":"Topic lookup","inputSchema":{"type":"object","properties":{
                        "channel":{"type":"string"},"n":{"type":"integer","minimum":1},"filters":{"type":"object","properties":{"region":{"type":"string","x-mcp-header":"Region"}}}},
                        "required":["channel","n"],"additionalProperties":false},"outputSchema":{"type":"object","required":["found"]}}
                ],"nextCursor":"step-2"}),
                "tools/list" => {
                    if mode == 1 {
                        return Err(Error::Unavailable);
                    }
                    if mode == 2 {
                        return Reply::ok(
                            json!({"jsonrpc":"2.0","id":p.id,"result":{"resultType":"complete","tools":[],"nextCursor":"step-2"}}),
                        );
                    }
                    if mode == 3 {
                        self.offered.notify_one();
                        self.release.notified().await;
                    }
                    json!({"tools":[]})
                }
                "resources/list" => {
                    json!({"resources":[{"name":"Local","uri":"note://local"},{"name":"Private","uri":"note://other"}]})
                }
                "prompts/list" => {
                    json!({"prompts":[{"name":"explain","arguments":[{"name":"topic","required":true}]}]})
                }
                "tools/call" => {
                    self.calls.fetch_add(1, Ordering::Relaxed);
                    assert_eq!(p.headers["mcp-name"], "find");
                    assert_eq!(p.headers["mcp-param-region"], "=?base64?w6k=?=");
                    if mode == 5 {
                        self.offered.notify_one();
                        self.release.notified().await;
                    }
                    if mode == 6 {
                        return Err(Error::Interrupted);
                    }
                    if mode == 8 {
                        json!({"content":[{"type":"text","text":"password=synthetic credential"}]})
                    } else if mode == 7 {
                        json!({"content":[{"type":"text","text":"failed"}],"isError":true})
                    } else {
                        json!({"content":[{"type":"text","text":"found"},{"type":"image","mimeType":"image/png","data":"YQ=="}],"structuredContent":{"found":true},"_meta":{"privateField":"never returned"}})
                    }
                }
                "prompts/get" => {
                    json!({"messages":[{"role":"user","content":{"type":"text","text":"summary"}}]})
                }
                "resources/read" => json!({"contents":[{"uri":"note://local","text":"note"}]}),
                _ => return Err(Error::Unsupported),
            };
            result["resultType"] = json!("complete");
            Reply::ok(json!({"jsonrpc":"2.0","id":p.id,"result":result}))
        })
    }
    fn listen(&self, p: Packet, mut l: Listener) -> Pending<'_, ()> {
        Box::pin(async move {
            p.before_send()?;
            assert_eq!(p.method, "subscriptions/listen");
            let ack = json!({"jsonrpc":"2.0","method":"notifications/subscriptions/acknowledged","params":{"_meta":{"io.modelcontextprotocol/subscriptionId":p.id},"notifications":{"toolsListChanged":true}}});
            l.receive(&ack)?;
            *self.listener.lock().unwrap() = Some(l);
            Ok(())
        })
    }
    fn cancel(&self, _: Era, _: u64) {}
    fn shutdown(&self) {}
}
fn call(h: &Hub, query: &str, params: Value) -> Result<Approved> {
    let s = principal();
    let found = h.search(&s, query, None)?;
    let handle = found.hits.first().ok_or(Error::Unavailable)?.handle.clone();
    let call = Call {
        id: CallId::new("test").unwrap(),
        name: "call_tool".into(),
        arguments: json!({"handle":handle,"arguments":params}),
    };
    let exposure = h.surface(&s, Dialect::ChatCompletions, &Default::default())?;
    let intent = h.review(&s, &exposure, &call)?;
    let stamp = intent.authorization();
    intent.approve(&s, &call, &stamp)
}
fn valid(h: &Hub) -> Approved {
    call(
        h,
        "find",
        json!({"n":1,"channel":"private","filters":{"region":"é"}}),
    )
    .unwrap()
}

#[tokio::test]
async fn grant_filters_pagination_and_schema_check() {
    let h = hub();
    let s = principal();
    let fake = Arc::new(Script::default());
    assert_eq!(h.search(&s, "notes", None).unwrap().lazy.len(), 1);
    let diff = h.connect(&id("notes"), fake.clone(), 1).await.unwrap();
    assert_eq!((diff.pages, diff.added, diff.rejected), (4, 3, 2));
    assert_eq!(h.search(&s, "", None).unwrap().hits.len(), 3);
    assert!(
        h.search(&s, "secret-undeclared", None)
            .unwrap()
            .hits
            .is_empty()
    );
    let mut other = s.clone();
    other.auth_generation = 2;
    assert!(h.search(&other, "", None).is_err());
    for bad in [
        json!({}),
        json!({"channel":"foreign","n":1}),
        json!({"channel":"private","n":0}),
        json!({"channel":"private","n":9,"extra":1}),
    ] {
        assert!(call(&h, "find", bad).is_err())
    }
    assert_eq!(fake.calls.load(Ordering::Relaxed), 0);
    let result = h.invoke(valid(&h)).await.unwrap();
    assert_eq!(result.value["structuredContent"]["found"], true);
    assert_eq!(result.value["content"][1]["type"], "image");
    assert!(!result.text().unwrap().contains("privateField"));
    assert!(call(&h, "explain", json!({})).is_err());
    assert!(
        h.invoke(call(&h, "explain", json!({"topic":"help"})).unwrap())
            .await
            .is_ok()
    );
    assert!(
        h.invoke(call(&h, "Local", json!({})).unwrap())
            .await
            .is_ok()
    );
    fake.mode.store(7, Ordering::Release);
    assert!(h.invoke(valid(&h)).await.unwrap().error);
}
#[tokio::test]
async fn stale_refresh_and_burst() {
    let h = hub();
    let fake = Arc::new(Script::default());
    h.connect(&id("notes"), fake.clone(), 1).await.unwrap();
    let old = valid(&h);
    for _ in 0..100 {
        fake.notify()
    }
    assert_eq!(h.status()[0].health, Health::Stale);
    assert!(h.invoke(old).await.is_err());
    for (mode, error) in [(1, Error::Unavailable), (2, Error::CursorGap)] {
        fake.mode.store(mode, Ordering::Release);
        assert_eq!(h.refresh(&id("notes")).await.unwrap_err(), error);
        assert!(h.search(&principal(), "", None).unwrap().hits.is_empty());
    }
    fake.mode.store(3, Ordering::Release);
    let pending = tokio::spawn({
        let h = h.clone();
        async move { h.refresh(&id("notes")).await }
    });
    fake.offered.notified().await;
    assert!(h.refresh(&id("notes")).await.unwrap().coalesced);
    h.disconnect(&id("notes")).unwrap();
    h.connect(&id("notes"), Arc::new(Script::default()), 2)
        .await
        .unwrap();
    fake.release.notify_waiters();
    assert!(pending.await.unwrap().is_err());
    assert!(h.invoke(valid(&h)).await.is_ok());
    assert_eq!(fake.calls.load(Ordering::Relaxed), 0);
}
#[tokio::test]
async fn revoke_before_and_after_commit_boundary() {
    for (mode, issued) in [(4, 0), (5, 1)] {
        let h = hub();
        let fake = Arc::new(Script::default());
        h.connect(&id("notes"), fake.clone(), 1).await.unwrap();
        fake.mode.store(mode, Ordering::Release);
        let op = valid(&h);
        let running = tokio::spawn({
            let h = h.clone();
            async move { h.invoke(op).await }
        });
        fake.offered.notified().await;
        h.disable(&id("notes")).unwrap();
        let err = running.await.unwrap().unwrap_err();
        assert_eq!(
            err,
            if issued == 0 {
                Error::RevisionConflict
            } else {
                Error::DeliveryUnknown
            }
        );
        assert_eq!(fake.calls.load(Ordering::Relaxed), issued);
    }
}

#[tokio::test]
async fn aliases_and_host_grants_are_not_transferable() {
    let h = hub();
    h.connect(&id("notes"), Arc::new(Script::default()), 1)
        .await
        .unwrap();
    let page = h.search(&principal(), "find", None).unwrap();
    let old = page.hits[0].handle.clone();
    let alias = page.hits[0].alias.clone();
    let op = valid(&h);
    let mut changed = server();
    changed.id = id("other");
    changed.grants.tools.get_mut("find").unwrap().alias = Some(alias);
    h.add(changed).unwrap();
    h.disable(&id("notes")).unwrap();
    assert!(h.invoke(op).await.is_err());
    assert_eq!(
        h.connect(&id("other"), Arc::new(Script::default()), 2)
            .await
            .unwrap_err(),
        Error::RequestConflict
    );
    assert!(h.describe(&principal(), &old).is_err());
    assert!(
        h.search(&principal(), "find", None)
            .unwrap()
            .hits
            .is_empty()
    );
    let mut replacement = server();
    replacement.exposure = Exposure::Hidden;
    h.replace(replacement).unwrap();
    h.connect(&id("notes"), Arc::new(Script::default()), 2)
        .await
        .unwrap();
    assert!(h.search(&principal(), "", None).unwrap().hits.is_empty());
    assert_eq!(
        h.status()
            .iter()
            .find(|s| s.id == id("notes"))
            .unwrap()
            .descriptors,
        0
    );
}
#[tokio::test]
async fn idle_service_releases_the_transport() {
    let h = hub();
    let mut config = server();
    config.limits.idle_ms = 110;
    h.replace(config).unwrap();
    h.connect(&id("notes"), Arc::new(Script::default()), 2)
        .await
        .unwrap();
    let watching = h.monitor(&id("notes")).unwrap();
    let op = valid(&h);
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        while h.status()[0].health != Health::Offline {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await
        }
    })
    .await
    .unwrap();
    assert!(h.invoke(op).await.is_err());
    drop(watching);
}
#[test]
fn disabled_fixture_has_no_authority_and_transport_settings_are_bounded() {
    let sample: Value = serde_json::from_str(include_str!("../../examples/mcp.json")).unwrap();
    let server: Server = serde_json::from_value(sample["servers"][0].clone()).unwrap();
    let h = Hub::new(
        principal(),
        Privacy::default(),
        Budget::new(Resources::default()).unwrap(),
        id("one"),
    )
    .unwrap();
    h.add(server.clone()).unwrap();
    assert_eq!(h.status()[0].health, Health::Disabled);
    assert!(h.server(&id("notes")).is_err());
    let mut overflow = sample["servers"][0].clone();
    overflow["limits"]["descriptors"] = json!(99999);
    assert!(serde_json::from_value::<Server>(overflow).is_err());
    for (field, value) in [
        ("schema_depth", 33),
        ("pages", 0),
        ("descriptors", 4097),
        ("result_bytes", 262145),
        ("timeout_ms", 1),
    ] {
        let mut v = sample["servers"][0].clone();
        v["limits"][field] = json!(value);
        let invalid: Server = serde_json::from_value(v).unwrap();
        assert!(invalid.validate(&Privacy::default()).is_err());
    }
}
#[cfg(feature = "transport")]
#[test]
fn scoped_credentials_require_matching_endpoint_and_reviewer() {
    use antigem_mcp::transport::Review;
    let mut one = server();
    one.connect = Connect::Eager;
    one.endpoint =
        serde_json::from_value(json!({"kind":"http","url":"https://a.invalid/mcp","bearer":true}))
            .unwrap();
    let first = Review::new(Arc::new(one.clone()), principal(), &Privacy::default()).unwrap();
    let cred = first.bind("fixture-only-credential".into()).unwrap();
    one.endpoint =
        serde_json::from_value(json!({"kind":"http","url":"https://b.invalid/mcp","bearer":true}))
            .unwrap();
    let second = Review::new(Arc::new(one), principal(), &Privacy::default()).unwrap();
    let seal = second.stamp().to_owned();
    assert!(matches!(
        second.approve(&principal(), &seal, Some(cred), &Budget::process()),
        Err(Error::Authentication)
    ));
    let mut other = principal();
    other.binding.owner_generation += 1;
    let seal = first.stamp().to_owned();
    assert!(matches!(
        first.approve(&other, &seal, None, &Budget::process()),
        Err(Error::WrongBinding)
    ));
}

#[tokio::test]
async fn approval_expires_while_connecting_and_unsafe_reply_cannot_claim_refusal() {
    let h = hub();
    let peer = Arc::new(Script::default());
    let mut cfg = server();
    cfg.grants.tools.get_mut("find").unwrap().effect = Effect::Write;
    h.replace(cfg).unwrap();
    h.connect(&id("notes"), peer.clone(), 1).await.unwrap();
    let user = principal();
    let view = h
        .surface(&user, Dialect::ChatCompletions, &Default::default())
        .unwrap();
    let hits = h.search(&user, "find", None).unwrap();
    let request = Call {
        id: CallId::new("pending").unwrap(),
        name: "call_tool".into(),
        arguments: json!({"handle":hits.hits[0].handle,"arguments":{"n":1,"channel":"private","filters":{"region":"é"}}}),
    };
    let op = h
        .review(&user, &view, &request)
        .unwrap()
        .constrain(std::time::Duration::from_millis(200));
    let stamp = op.authorization();
    let approved = op.approve(&user, &request, &stamp).unwrap();
    peer.mode.store(4, Ordering::Release);
    let issued = tokio::spawn({
        let h = h.clone();
        async move { h.invoke(approved).await }
    });
    tokio::time::timeout(std::time::Duration::from_secs(2), peer.offered.notified())
        .await
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(220)).await;
    peer.release.notify_one();
    assert_eq!(issued.await.unwrap().unwrap_err(), Error::Expired);
    assert_eq!(peer.calls.load(Ordering::Relaxed), 0);
    peer.mode.store(8, Ordering::Release);
    assert_eq!(
        h.invoke(valid(&h)).await.unwrap_err(),
        Error::DeliveryUnknown
    );
    assert_eq!(peer.calls.load(Ordering::Relaxed), 1);
}
