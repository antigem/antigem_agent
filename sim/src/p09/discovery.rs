use super::*;
use antigem_engine::{Frame, Pair, Request};
use antigem_mcp::{
    catalog::{NATIVE_SEARCH, Surface},
    prefix::{Prefix, Timing},
    protocol::{Listener, Packet, Peer, Pending, Reply},
};
use antigem_providers::{
    plan::{Plan, Preparation, Preset, Profile, Source, SourceKind},
    wire::{Continuation, decode::Decoder},
};
use std::{
    collections::BTreeSet,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};
use tokio::sync::Notify;

struct Catalog {
    stem: String,
    size: usize,
    listings: AtomicUsize,
    calls: AtomicUsize,
    blocked: AtomicBool,
    waiting: Notify,
    release: Notify,
    listener: Mutex<Option<Listener>>,
}
impl Catalog {
    fn new(name: &str, size: usize) -> Arc<Self> {
        Arc::new(Self {
            stem: name.into(),
            size,
            listings: AtomicUsize::new(0),
            calls: AtomicUsize::new(0),
            blocked: AtomicBool::new(false),
            waiting: Notify::new(),
            release: Notify::new(),
            listener: Mutex::new(None),
        })
    }
    fn name(&self, i: usize) -> String {
        format!("{}_{}", self.stem, i)
    }
    fn config(&self, exposure: Exposure) -> Server {
        let mut cfg:Server=serde_json::from_value(json!({"id":self.stem,"label":self.stem,"endpoint":{"kind":"host","service":"fake"},"notifications":true,
            "connect":"eager","exposure":exposure})).unwrap();
        for i in 0..self.size {
            cfg.grants.tools.insert(
                self.name(i),
                Rule {
                    effect: if self.stem == "Deploy" {
                        Effect::Write
                    } else {
                        Effect::Read
                    },
                    ..Default::default()
                },
            );
        }
        cfg
    }
    fn burst(&self, n: usize) {
        let mut l = self.listener.lock().unwrap();
        let l = l.as_mut().unwrap();
        for _ in 0..n {
            l.receive(&changed(&json!(l.id))).unwrap()
        }
    }
    async fn activate(self: &Arc<Self>, hub: &Hub, exposure: Exposure) {
        hub.add(self.config(exposure)).unwrap();
        hub.connect(&id(&self.stem), self.clone(), 1).await.unwrap();
    }
}
impl Peer for Catalog {
    fn request(&self, p: Packet) -> Pending<'_, Reply> {
        Box::pin(async move {
            p.before_send()?;
            let msg: Value = decode(&p.body)?;
            let params = &msg["params"];
            let mut reply = match p.method.as_str() {
                "server/discover" => {
                    json!({"supportedVersions":["2026-07-28"],"capabilities":{"tools":{"listChanged":true}}})
                }
                "tools/list" => {
                    self.listings.fetch_add(1, Ordering::AcqRel);
                    let start = params["cursor"]
                        .as_str()
                        .unwrap_or("0")
                        .parse::<usize>()
                        .unwrap();
                    if start > 0 && self.blocked.load(Ordering::Acquire) {
                        self.waiting.notify_one();
                        self.release.notified().await
                    }
                    let end = (start + 32).min(self.size);
                    let tools=(start..end).map(|i|json!({"name":self.name(i),"description":"Synthetic private catalog item",
                        "inputSchema":{"type":"object","properties":{"key":{"type":"string"}},"required":["key"],"additionalProperties":false}})).collect::<Vec<_>>();
                    let mut result = json!({"tools":tools});
                    if end < self.size {
                        result["nextCursor"] = json!(end.to_string())
                    }
                    result
                }
                "tools/call" => {
                    self.calls.fetch_add(1, Ordering::AcqRel);
                    if params["arguments"]["key"] != "one" {
                        return Err(Error::InvalidMessage);
                    }
                    json!({"content":[{"type":"text","text":"fixture note"}]})
                }
                _ => return Err(Error::Unsupported),
            };
            reply["resultType"] = json!("complete");
            Reply::ok(json!({"jsonrpc":"2.0","id":p.id,"result":reply}))
        })
    }
    fn listen(&self, p: Packet, mut l: Listener) -> Pending<'_, ()> {
        Box::pin(async move {
            p.before_send()?;
            l.receive(&json!({"jsonrpc":"2.0","method":"notifications/subscriptions/acknowledged","params":{"_meta":{"io.modelcontextprotocol/subscriptionId":p.id},"notifications":{"toolsListChanged":true}}}))?;
            *self.listener.lock().unwrap() = Some(l);
            Ok(())
        })
    }
    fn cancel(&self, _: Era, _: u64) {}
    fn shutdown(&self) {}
}
fn call(name: &str, args: Value) -> Call {
    Call {
        id: CallId::new("search-1").unwrap(),
        name: name.into(),
        arguments: args,
    }
}
fn approve(h: &Hub, surface: &Surface, c: &Call) -> Result<Approved> {
    let op = h.review(&session(), surface, c)?;
    let seal = op.authorization();
    op.approve(&session(), c, &seal)
}
fn profile(d: Dialect) -> Profile {
    let mut p = Profile::preset(
        Preset::Coding,
        "https://peer.invalid/chat".into(),
        "sim".into(),
    );
    p.credential = None;
    p.stream = false;
    p.context_tokens = 131072;
    p.route.dialect = d;
    p.sources.push(Source {
        id: "stable".into(),
        revision: 1,
        kind: SourceKind::History,
        enabled: true,
        required: true,
        text: Some("abcdef".repeat(40000)),
    });
    p
}
fn plan(s: &Surface, p: &Profile, pairs: Vec<Pair>, prior: Option<&Continuation>) -> Plan {
    let mut schemas = antigem_native::workspace::schemas(false);
    schemas.retain(|name, _| {
        matches!(
            name.as_str(),
            "read_file" | "search" | "list_files" | "ask_user"
        )
    });
    schemas.extend(s.schemas.clone());
    let tools = schemas.keys().cloned().collect();
    let request = Request {
        text: "Act on the request".into(),
        profile_revision: p.revision,
        tools,
        pairs,
    };
    Preparation {
        privacy: &Privacy::default(),
        schemas: &schemas,
        grant_generation: 1,
        now: 0,
        credential_version: None,
    }
    .with_options(p, &request, &Budget::process(), None, None, prior)
    .unwrap()
}
fn surface(h: &Hub) -> Surface {
    h.surface(&session(), Dialect::ChatCompletions, &Default::default())
        .unwrap()
}
fn event(delta: Value, finish: Value) -> String {
    format!(
        "data: {}\n\n",
        json!({"choices":[{"index":0,"delta":delta,"finish_reason":finish}]})
    )
}
pub(super) async fn live(o: &mut Observed) -> Check {
    let h = new_hub();
    let deploy = Catalog::new("Deploy", 33);
    deploy.activate(&h, Exposure::Portable).await;
    let profile = profile(Dialect::ChatCompletions);
    let initial = surface(&h);
    let first = plan(&initial, &profile, vec![], None);
    let body = first.body().unwrap();
    let manifest: Value = serde_json::from_str(body).unwrap();
    o.check(
        manifest["tools"].as_array().unwrap().len() == 7
            && !body.contains("Deploy")
            && !body.contains("Notes")
            && first.manifest().estimated_input_tokens >= 80000,
        "stable four built-ins and three local discovery tools, long history",
    )?;
    let old = h.search(&session(), "Deploy_0", None).unwrap().hits[0]
        .handle
        .clone();
    let old_args = json!({"handle":old,"arguments":{"key":"one"}});
    let prior = approve(&h, &initial, &call("call_tool", old_args.clone())).unwrap();
    let mut decoder = antigem_providers::chat::Decoder::new(true, 65536, Privacy::default());
    let encoded = old_args.to_string();
    let start = event(
        json!({"tool_calls":[{"index":0,"id":"deploy","type":"function","function":{"name":"call_tool","arguments":&encoded[..10]}}]}),
        Value::Null,
    );
    let draft = decoder.feed(start.as_bytes()).unwrap();
    o.check(
        draft
            .frames
            .iter()
            .any(|f| matches!(f, Frame::Draft { .. })),
        "first actual tool argument fragment is provisional",
    )?;
    deploy.blocked.store(true, Ordering::Release);
    let refresh = tokio::spawn({
        let h = h.clone();
        async move { h.refresh(&id("Deploy")).await }
    });
    timeout(Duration::from_secs(2), deploy.waiting.notified())
        .await
        .map_err(|_| "delayed page")?;
    h.disable(&id("Deploy")).unwrap();
    let notes = Catalog::new("Notes", 2);
    notes.activate(&h, Exposure::Portable).await;
    deploy.release.notify_waiters();
    o.check(
        refresh.await.unwrap().is_err() && h.invoke(prior).await.is_err(),
        "obsolete refresh and previous approval rejected",
    )?;
    let tail = event(
        json!({"tool_calls":[{"index":0,"function":{"arguments":&encoded[10..]}}]}),
        json!("tool_calls"),
    );
    decoder
        .feed(format!("{tail}data: [DONE]\n\n").as_bytes())
        .unwrap();
    let mut complete = decoder.finish().unwrap();
    let Some(Frame::Calls(calls)) = complete.frames.pop() else {
        return Err("expected call".into());
    };
    o.check(
        approve(&h, &initial, &calls[0]).is_err() && deploy.calls.load(Ordering::Acquire) == 0,
        "old call cannot dispatch after its final fragment",
    )?;
    let current = surface(&h);
    let next = plan(&current, &profile, vec![], None);
    o.check(
        first.body() == next.body(),
        "portable prefix and request bytes identical",
    )?;
    let query = call("search_tools", json!({"query":"Notes_0"}));
    let result = h
        .invoke(approve(&h, &current, &query).unwrap())
        .await
        .unwrap();
    let query_result = result.text().unwrap();
    let handle = result.value["hits"][0]["handle"].clone();
    let actual = call(
        "call_tool",
        json!({"handle":handle,"arguments":{"key":"one"}}),
    );
    let real = h
        .invoke(approve(&h, &current, &actual).unwrap())
        .await
        .unwrap();
    o.check(
        real.value["content"][0]["text"] == "fixture note"
            && notes.calls.load(Ordering::Acquire) == 1
            && deploy.calls.load(Ordering::Acquire) == 0,
        "one authorized Notes read, zero Deploy calls",
    )?;
    let appended = plan(
        &current,
        &profile,
        vec![Pair {
            call: query,
            status: Status::Success,
            content: query_result,
        }],
        None,
    );
    let delta = Prefix::capture(&next)
        .unwrap()
        .compare(&Prefix::capture(&appended).unwrap())
        .unwrap();
    o.check(
        delta.identical_bytes >= 240000
            && delta
                .first_changed
                .as_deref()
                .is_some_and(|s| s.starts_with("message")),
        "only a real search result extends the prefix",
    )?;
    o.metrics = json!({"deploy":0,"notes":1,"longHistoryBytes":240000,"next":delta});
    o.reads = 1;
    o.requests = 2;
    Ok(())
}

pub(super) async fn scale(o: &mut Observed) -> Check {
    let h = new_hub();
    let pool = Budget::process();
    let baseline = pool.stats().current;
    let mut listings = 0;
    let mut peers = vec![];
    for i in 0..4 {
        let service = Catalog::new(&format!("service{i}"), 250);
        service.activate(&h, Exposure::Portable).await;
        listings += service.listings.load(Ordering::Acquire);
        peers.push(service)
    }
    let disabled = Catalog::new("Disabled", 1);
    let mut cfg = disabled.config(Exposure::Portable);
    cfg.connect = Connect::Disabled;
    h.add(cfg).unwrap();
    o.check(
        h.connect(&id("Disabled"), disabled.clone(), 1)
            .await
            .is_err()
            && disabled.listings.load(Ordering::Acquire) == 0,
        "disabled server never receives discovery",
    )?;
    let mut profile = profile(Dialect::ChatCompletions);
    profile.sources.clear();
    let p = plan(&surface(&h), &profile, vec![], None);
    let mut samples = vec![];
    let mut lengths = vec![];
    for i in 0..10 {
        let needle = format!("service{}_{}", i % 4, 249 - i);
        let start = Instant::now();
        let result = h.search(&session(), &needle, None).unwrap();
        samples.push(start.elapsed().as_micros() as u64);
        assert_eq!(result.hits[0].name, needle);
        lengths.push(encode(&result).unwrap().len());
    }
    let mut cursor = None;
    let mut unique = BTreeSet::new();
    loop {
        let page = h.search(&session(), "", cursor.as_ref()).unwrap();
        for hit in page.hits {
            assert!(unique.insert(hit.handle))
        }
        if !page.more {
            break;
        }
        cursor = page.cursor;
        if cursor.is_none() {
            return Err("missing cursor".into());
        }
    }
    o.check(
        unique.len() == 1000 && listings == 32 && !p.body().unwrap().contains("service0_"),
        "1000 authorized tools on four peers, bounded pages, no inventory in model request",
    )?;
    let used = pool.stats().current - baseline;
    let before = pool.stats().current;
    let _watch = h.monitor(&id("service0")).unwrap();
    peers[0].burst(100);
    timeout(Duration::from_secs(2), async {
        while h
            .status()
            .iter()
            .find(|v| v.id == id("service0"))
            .unwrap()
            .health
            != Health::Ready
        {
            tokio::time::sleep(Duration::from_millis(5)).await
        }
    })
    .await
    .map_err(|_| "coalescing")?;
    o.check(
        peers[0].listings.load(Ordering::Acquire) == 16 && pool.stats().current <= before + 4096,
        "one eight-page refresh for burst of 100, old allocation retired",
    )?;
    o.metrics = json!({"services":4,"visible":1000,"listPages":listings,"searchUs":samples,"hitBytes":lengths,"trackedDelta":used,"previewBytes":p.payload().len(),"callsToFirstHit":1});
    h.shutdown();
    Ok(())
}
fn diff(p: &Plan, q: &Plan) -> antigem_mcp::prefix::Comparison {
    Prefix::capture(p)
        .unwrap()
        .compare(&Prefix::capture(q).unwrap())
        .unwrap()
}
pub(super) async fn prefixes(o: &mut Observed) -> Check {
    let h = new_hub();
    let first = Catalog::new("Deploy", 2);
    first.activate(&h, Exposure::Eager).await;
    let p = profile(Dialect::ChatCompletions);
    let old = surface(&h);
    let eager = plan(&old, &p, vec![], None);
    let notes = Catalog::new("Notes", 2);
    notes.activate(&h, Exposure::Eager).await;
    h.disable(&id("Deploy")).unwrap();
    let after = plan(&surface(&h), &p, vec![], None);
    let changed = diff(&eager, &after);
    o.check(
        changed
            .first_changed
            .as_ref()
            .is_some_and(|k| k.starts_with("tool definitions"))
            && changed.identical_bytes >= 240000
            && h.recheck_surface(&old).is_err(),
        "eager schema change detected at first differing tool",
    )?;
    let mut edit = p.clone();
    edit.base = Some("different instruction".into());
    let instruction = diff(&after, &plan(&surface(&h), &edit, vec![], None));
    edit = p.clone();
    edit.account = AccountId::new("other").unwrap();
    let account = diff(&after, &plan(&surface(&h), &edit, vec![], None));
    edit = p.clone();
    edit.sources[0].text = Some("bounded compacted source".into());
    let compact = diff(&after, &plan(&surface(&h), &edit, vec![], None));
    o.check(
        !account.compatible_binding
            && instruction.first_changed.as_deref() == Some("message[0]")
            && compact.first_changed.as_deref() == Some("message[1]"),
        "account isolation and earliest changed instruction or compacted segment",
    )?;
    let restored = plan(&surface(&h), &p, vec![], None);
    o.check(
        diff(&after, &restored).first_changed.is_none(),
        "unchanged exposure projects identical bytes",
    )?;
    h.shutdown();
    let h = new_hub();
    let route = Catalog::new("Notes", 2);
    route.activate(&h, Exposure::Native).await;
    let mut p = profile(Dialect::Responses);
    p.route.client_search = true;
    let initial = h
        .surface(&session(), Dialect::Responses, &BTreeSet::new())
        .unwrap();
    let native = plan(&initial, &p, vec![], None);
    let data: Value = serde_json::from_str(native.body().unwrap()).unwrap();
    o.check(
        data["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["type"] == "tool_search" && item["execution"] == "client")
            && !native.body().unwrap().contains("Synthetic private catalog"),
        "client search withholds schemas",
    )?;
    let result = json!({"id":"reply-1","status":"completed","output":[{"type":"tool_search_call","execution":"client","status":"completed","call_id":"native-1","arguments":{"query":"Notes_0"}}],
        "usage":{"input_tokens":81000,"output_tokens":20,"input_tokens_details":{"cached_tokens":77000,"cache_write_tokens":1000}}});
    let mut decoder = Decoder::for_plan(&native, Privacy::default());
    decoder.feed(&encode(&result).unwrap()).unwrap();
    let mut decoded = decoder.finish_with_details().unwrap();
    let Some(Frame::Calls(mut calls)) = decoded.batch.frames.pop() else {
        return Err("missing native search call".into());
    };
    let search = calls.pop().unwrap();
    assert_eq!(search.name, NATIVE_SEARCH);
    let out = h
        .invoke(approve(&h, &initial, &search).unwrap())
        .await
        .unwrap();
    let loaded = out.loaded.iter().cloned().collect();
    let next = h.surface(&session(), Dialect::Responses, &loaded).unwrap();
    let plan2 = plan(
        &next,
        &p,
        vec![Pair {
            call: search,
            status: Status::Success,
            content: out.text().unwrap(),
        }],
        Some(&decoded.continuation),
    );
    let data: Value = serde_json::from_str(plan2.body().unwrap()).unwrap();
    let tail = data["input"].as_array().unwrap().last().unwrap();
    let alias = tail["tools"][0]["name"].as_str().unwrap();
    o.check(
        tail["type"] == "tool_search_output"
            && tail["call_id"] == "native-1"
            && tail["execution"] == "client"
            && next.handles(alias)
            && !initial.handles(alias),
        "native result correlated to actual search and loaded alias",
    )?;
    let pending = approve(&h, &next, &call(alias, json!({"key":"one"}))).unwrap();
    h.disconnect(&id("Notes")).unwrap();
    o.check(
        h.invoke(pending).await.is_err() && h.recheck_surface(&next).is_err(),
        "disconnect retires native approval",
    )?;
    h.connect(&id("Notes"), route.clone(), 2).await.unwrap();
    let loaded_again = h.surface(&session(), Dialect::Responses, &loaded).unwrap();
    o.check(
        !loaded_again.handles(alias),
        "reconnect with changed credentials requires rediscovery",
    )?;
    let simulated = Timing::default().finish(decoded.usage, None, true);
    o.check(
        simulated
            .reported
            .is_some_and(|v| v.cached == 77000 && v.cache_write == 1000),
        "simulated usage remains separate from prefix estimates",
    )?;
    o.metrics = json!({"syntheticHistoryTokens":80000,"eager":changed,"instruction":instruction,"compacted":compact,"account":account,"native":diff(&native,&plan2),
        "nativeExtraTurns":1,"nativeBytes":native.payload().len(),"eagerBytes":eager.payload().len(),"simulatedUsage":simulated,"actualProviderSpend":null});
    Ok(())
}
