use super::*;
use antigem_contract::*;
use antigem_engine::{Frame, Pair, Request, budget::Budget};
use antigem_providers::{
    editor::*,
    plan::*,
    privacy::Privacy,
    recovery::*,
    wire::{
        Continuation,
        decode::{Decoded, Decoder},
    },
};
use std::{collections::BTreeMap, path::Path};
mod inventory;
mod network;
fn fixtures() -> Vec<Value> {
    serde_json::from_str(include_str!("../../cases/dialects.json")).unwrap()
}
fn profile(id: &str, stream: bool) -> Profile {
    let mut p = Profile::preset(
        Preset::Blank,
        "https://gateway.invalid/v1/{model}".into(),
        "manual".into(),
    );
    p.credential = None;
    p.stream = stream;
    p.route.dialect = serde_json::from_value(json!(id)).unwrap();
    if p.route.dialect == Dialect::Embeddings {
        p.route.operation = OperationKind::Embed
    }
    if p.route.dialect == Dialect::Custom {
        p.route.custom = Some(FieldMap {
            model_key: "engine".into(),
            messages_key: "turns".into(),
            text_pointer: "/result/answer".into(),
            done_pointer: "/result/done".into(),
            input_pointer: Some("/in".into()),
            output_pointer: Some("/out".into()),
        });
    }
    p
}
fn request() -> Request {
    Request {
        text: "hello".into(),
        profile_revision: 1,
        tools: vec![],
        pairs: vec![],
    }
}
fn prepare(p: &Profile) -> Result<Plan> {
    Preparation {
        privacy: &Privacy::default(),
        schemas: &BTreeMap::new(),
        grant_generation: 1,
        now: 0,
        credential_version: p.credential.as_ref().map(|_| 1),
    }
    .prepare(p, &request())
}
fn sse(events: &[Value]) -> Vec<u8> {
    events
        .iter()
        .map(|v| {
            format!(
                "data: {}\r\n\r\n",
                v.as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| v.to_string())
            )
        })
        .collect::<String>()
        .into_bytes()
}
fn body(f: &Value, stream: bool) -> Value {
    let mut expected = f["request"].clone();
    if stream {
        for (k, v) in f["stream_fields"].as_object().unwrap() {
            expected[k] = v.clone();
        }
    }
    expected
}
fn reply(f: &Value, stream: bool) -> Vec<u8> {
    if stream {
        sse(f["events"].as_array().unwrap())
    } else {
        f["reply"].to_string().into_bytes()
    }
}
fn decode_wire(p: &Profile, bytes: &[u8], size: usize) -> Result<(Vec<Frame>, Decoded)> {
    let mut result = vec![];
    let mut d = Decoder::for_profile(p, p.credential.as_ref().map(|_| 1), Privacy::default())?;
    for chunk in bytes.chunks(size) {
        let batch = d.feed(chunk)?;
        if batch
            .frames
            .iter()
            .any(|f| matches!(f, Frame::Calls(_) | Frame::Done))
        {
            return Err(Error::Protocol);
        }
        result.extend(batch.frames);
    }
    let decoded = d.finish_with_details()?;
    result.extend(decoded.batch.frames.iter().cloned());
    Ok((result, decoded))
}
pub(super) fn run(case: &Case, root: &Path, o: &mut Observed) -> Check {
    match case.id.as_str() {
        "provider-editor" => editor(o),
        "dialect-matrix" => matrix(case, o),
        "call-continuation" => calls(o),
        "tool-projection" => inventory::scale(o),
        "trace-retention" => inventory::privacy(root, o),
        "catalog" => inventory::run(case, root, o),
        "route-http" => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(network::run(o)),
        _ => Err("unknown P05 case".into()),
    }
}
fn rule(layer: Layer, n: u16) -> Rule {
    Rule {
        layer,
        settings: BTreeMap::from([("max_retries".into(), json!(n))]),
        ..Default::default()
    }
}
fn editor(o: &mut Observed) -> Check {
    let mut p = profile("chat_completions", false);
    p.route
        .query
        .insert("api-version".into(), "2027 test".into());
    p.route.deployment = Some("blue-1".into());
    p.endpoint = "https://azure.invalid/openai/deployments/{deployment}/chat/completions".into();
    p.headers.insert("X-Original".into(), "test".into());
    p.route.headers.insert("x-original".into(), None);
    p.route
        .headers
        .insert("X-New".into(), Some("approved".into()));
    p.route.compatibility_fields.insert("x_vendor".into());
    p.route.overlays = vec![
        Patch::Add {
            path: "/x_vendor".into(),
            value: json!({"old":1,"array":[]}),
        },
        Patch::Append {
            path: "/x_vendor/array".into(),
            value: json!(true),
        },
        Patch::Remove {
            path: "/x_vendor/old".into(),
        },
        Patch::Merge {
            path: "/x_vendor".into(),
            value: json!({"value":null,"text":"one"}),
        },
        Patch::Replace {
            path: "/x_vendor/text".into(),
            value: json!("two"),
        },
        Patch::Add {
            path: "/temperature".into(),
            value: json!(0.25),
        },
    ];
    let plan = prepare(&p).map_err(|e| e.to_string())?;
    let body: Value = serde_json::from_str(plan.body().unwrap()).unwrap();
    o.check(body["x_vendor"]==json!({"array":[true],"value":null,"text":"two"}) && body["temperature"]==0.25 &&
        !plan.headers().contains_key("x-original") && plan.headers()["x-new"]=="approved" && plan.endpoint()=="https://azure.invalid/openai/deployments/blue-1/chat/completions?api-version=2027%20test","typed wire patch sequence and deployment")?;
    for ptr in [
        "/tools",
        "/messages/0/content",
        "/input",
        "/authorization",
        "/max_tokens",
        "/stream",
        "/previous_response_id",
        "/unknown",
    ] {
        let mut denied = p.clone();
        denied.route.overlays.push(Patch::Add {
            path: ptr.into(),
            value: json!(65536),
        });
        o.check(
            prepare(&denied).is_err(),
            "blocked wire field or budget bypass",
        )?;
    }
    let mut other = p.clone();
    other
        .route
        .query
        .insert("api_key".into(), "forbidden".into());
    o.check(prepare(&other).is_err(), "static URL secret denied")?;
    let rates = Price {
        version: 1,
        currency: "USD".into(),
        input: 2_000_000,
        output: 3_000_000,
        cached: Some(1_000_000),
        cache_write: Some(4_000_000),
    };
    o.check(
        rates.micros(Units {
            input: 10,
            output: 3,
            cached: 4,
            cache_write: 2,
            reasoning: 1,
        }) == Ok(29),
        "cache subtotals and reasoning not added twice",
    )?;
    p.route.cap_micros = Some(1);
    o.check(prepare(&p).is_err(), "unknown price under cap")?;
    p.route.price = Some(rates);
    o.check(prepare(&p).is_err(), "insufficient worst-case capacity")?;
    p.route.cap_micros = Some(1_000_000);
    let account = Rule {
        account: Some(p.account.clone()),
        ..rule(Layer::Profile, 2)
    };
    let model = Rule {
        model: Some("manual".into()),
        ..rule(Layer::Profile, 3)
    };
    let operation = Rule {
        operation: Some(OperationKind::Chat),
        ..rule(Layer::Profile, 4)
    };
    let wrong = Rule {
        account: Some(AccountId::new("other").unwrap()),
        ..rule(Layer::Conversation, 5)
    };
    p.route.recovery_rules = vec![operation, model, account, wrong];
    let prep = Preparation {
        privacy: &Privacy::default(),
        schemas: &Default::default(),
        grant_generation: 1,
        now: 0,
        credential_version: None,
    };
    let once = prep
        .with_options(
            &p,
            &request(),
            &Budget::process(),
            None,
            Some(&rule(Layer::Invocation, 0)),
            None,
        )
        .unwrap();
    let normal = prepare(&p).unwrap();
    o.check(
        once.manifest().max_attempts == 1
            && normal.manifest().max_attempts == 5
            && once.body() == normal.body()
            && normal.manifest().reserved_micros.is_some(),
        "operation and one-request precedence, no wire leakage",
    )?;
    for bad in [json!(-1), json!(u64::MAX)] {
        let mut override_rule = rule(Layer::Invocation, 1);
        override_rule
            .settings
            .insert("headers_timeout_ms".into(), bad);
        o.check(
            resolve(&p, Some(&override_rule)).is_err(),
            "invalid duration",
        )?;
    }
    let mut privacy = Privacy::default();
    privacy.register("synthetic-private".into()).unwrap();
    let delta = compare(
        br#"{"a":"one","authorization":"synthetic-private"}"#,
        br#"{"a":"two","authorization":"new"}"#,
        &privacy,
    )
    .unwrap();
    o.check(
        delta.first_byte.is_some()
            && !json!(delta).to_string().contains("synthetic-private")
            && !json!(delta).to_string().contains("authorization"),
        "content-free inspection",
    )
}
fn matrix(case: &Case, o: &mut Observed) -> Check {
    let all = fixtures();
    let mut bodies = 0;
    for f in &all {
        let name = f["dialect"].as_str().unwrap();
        for stream in [false, true] {
            let mut p = profile(name, stream);
            if stream && f["events"].is_null() {
                o.check(prepare(&p).is_err(), "unavailable stream rejected")?;
                continue;
            }
            let plan = prepare(&p).map_err(|e| format!("{name} preview {e}"))?;
            let wire = plan.body().unwrap();
            o.check(
                serde_json::from_str::<Value>(wire).unwrap() == body(f, stream),
                "independent request body",
            )?;
            let bytes = reply(f, stream);
            for split in [1, 5, bytes.len()] {
                let (frames, decoded) = decode_wire(&p, &bytes, split)
                    .map_err(|e| format!("{name} split {split} {e}"))?;
                if frames
                    .iter()
                    .filter(|f| matches!(f, Frame::Usage { .. }))
                    .count()
                    != 1
                    || !matches!(frames.last(), Some(Frame::Done))
                {
                    return Err(format!("{name} terminal"));
                }
                if name == "embeddings" {
                    o.check(
                        decoded.embedding == Some(vec![0.5, -0.125]),
                        "typed embedding",
                    )?
                } else {
                    let output = frames
                        .iter()
                        .filter_map(|f| {
                            if let Frame::Text(t) = f {
                                Some(t.as_str())
                            } else {
                                None
                            }
                        })
                        .collect::<String>();
                    o.check(
                        output == "ok✓"
                            && decoded.usage.is_some_and(|u| u.input == 7 && u.output == 3),
                        "public Unicode and settled usage",
                    )?;
                }
            }
            let error = if stream {
                sse(&[f["error"].clone()])
            } else {
                f["error"].to_string().into_bytes()
            };
            o.check(
                decode_wire(&p, &error, 1).is_err()
                    && decode_wire(&p, b"data: {oops}\n\n", 1).is_err(),
                "error and malformed frames",
            )?;
            o.check(
                decode_wire(&p, &bytes[..bytes.len() / 2], 1).is_err(),
                "interrupted body",
            )?;
            p.max_response_bytes = 4;
            o.check(decode_wire(&p, &bytes, 3).is_err(), "response ceiling")?;
            bodies += 1;
            o.schedule.push(format!("{name} stream={stream}"));
        }
        let p = profile(name, false);
        for retries in [0, 2] {
            let mut p = p.clone();
            p.recovery = Policy {
                max_retries: retries,
                jitter_percent: 0,
                ..Default::default()
            };
            let mut op =
                Operation::new(prepare(&p).unwrap().manifest().recovery.clone(), 0, 3, 37).unwrap();
            op.start(0).unwrap();
            let answer = op.failure(Failure::new(Class::Network, Delivery::Unsent), 0);
            o.check(
                matches!(answer, Next::Retry { at: 1000, .. }) == (retries == 2),
                "dialect recovery allowance",
            )?;
            if retries == 2 {
                op.start(1000).unwrap();
                o.check(
                    op.failure(Failure::new(Class::Rate, Delivery::Unknown), 1000) == Next::Review
                        && op.next_wake().is_none(),
                    "no unconfirmed replay",
                )?;
            }
        }
    }
    let custom = &all[5];
    for framing in [Framing::Ndjson, Framing::JsonArray] {
        let mut p = profile("custom", true);
        p.route.framing = framing;
        let data = if framing == Framing::JsonArray {
            custom["events"].to_string()
        } else {
            custom["events"]
                .as_array()
                .unwrap()
                .iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        };
        o.check(
            decode_wire(&p, data.as_bytes(), 1).is_ok(),
            "custom array or NDJSON",
        )?;
    }
    o.metrics = json!({"dialects":all.len(),"bodies":bodies});
    o.check(
        case.expect["dialects"] == all.len() && case.expect["successfulBodies"] == bodies,
        "matrix complete",
    )
}
fn calls(o: &mut Observed) -> Check {
    let data: Value = serde_json::from_str(include_str!("../../cases/continuations.json")).unwrap();
    for name in ["responses", "messages", "gemini"] {
        let mut p = profile(name, true);
        p.preset = Preset::Coding;
        p.base = Some("review".into());
        p.route.aliases.insert("read_file".into(), "lookup".into());
        let events = data[name].as_array().unwrap();
        let mut frames = vec![];
        let mut d = Decoder::for_profile(&p, None, Privacy::default()).unwrap();
        for chunk in sse(events).chunks(3) {
            let batch = d.feed(chunk).map_err(|e| format!("{name} {e}"))?;
            frames.extend(batch.frames);
        }
        o.check(
            !frames.iter().any(|f| matches!(f, Frame::Calls(_))),
            "no draft execution",
        )?;
        let result = d.finish_with_details().map_err(|e| format!("{name} {e}"))?;
        let Frame::Calls(calls) = result.batch.frames.last().ok_or("missing calls")? else {
            return Err("not a call group".into());
        };
        o.check(
            calls.len() == if name == "responses" { 1 } else { 2 }
                && calls[0].name == "read_file"
                && calls[0].arguments == json!({"path":"x"})
                && result.usage.is_some_and(|u| u.input == 12 && u.output == 3),
            "complete ordered group and usage",
        )?;
        let mut r = request();
        r.tools.push("read_file".into());
        for c in calls {
            r.pairs.push(Pair {
                call: c.clone(),
                status: Status::Success,
                content: "observed".into(),
            });
        }
        let schemas = BTreeMap::from([(
            "read_file".into(),
            json!({"name":"read_file","parameters":{"type":"object"}}),
        )]);
        let prep = Preparation {
            privacy: &Privacy::default(),
            schemas: &schemas,
            grant_generation: 1,
            now: 0,
            credential_version: None,
        };
        let project = |p: &Profile, r: &Request, prior: &Continuation| {
            prep.with_options(p, r, &Budget::process(), None, None, Some(prior))
        };
        let plan =
            project(&p, &r, &result.continuation).map_err(|e| format!("{name} projection {e}"))?;
        let mut bytes = vec![];
        plan.payload().copy(&mut bytes).unwrap();
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        let preview = serde_json::to_string(&plan).unwrap();
        o.check(
            !preview.contains("synthetic-opaque")
                && !preview.contains("not-for-display")
                && !format!("{:?}", result.continuation).contains("synthetic-opaque"),
            "opaque state excluded from preview and diagnostics",
        )?;
        match name {
            "responses" => o.check(
                value["input"][2]["call_id"] == "tool-1"
                    && value["input"][3]["type"] == "function_call_output"
                    && result.continuation.receipt().unwrap().as_str() == "resp-42",
                "response receipt and typed output",
            )?,
            "messages" => o.check(
                value["system"][0]["text"] == "review"
                    && value["messages"][1]["content"][0]["signature"] == "synthetic-opaque"
                    && value["messages"][2]["content"][1]["tool_use_id"] == "tool-2",
                "signed block and grouped results",
            )?,
            _ => o.check(
                value["contents"][1]["parts"][0]["thoughtSignature"] == "synthetic-opaque"
                    && value["contents"][2]["parts"][0]["functionResponse"]["id"] == "tool-1",
                "Gemini signature and ID",
            )?,
        }
        if name != "responses" {
            let mut reordered = r.clone();
            reordered.pairs.reverse();
            o.check(
                project(&p, &reordered, &result.continuation).is_err(),
                "reordered group rejected",
            )?;
        }
        let mut changed = p.clone();
        changed.account = AccountId::new("other").unwrap();
        o.check(
            project(&changed, &r, &result.continuation).is_err(),
            "account change drops opaque binding",
        )?;
        o.check(
            decode_wire(&p, &sse(&events[..events.len() - 1]), 5).is_err(),
            "finished item without terminal cannot run",
        )?;
    }
    let blocked = json!({"promptFeedback":{"blockReason":"SAFETY"}});
    o.check(
        decode_wire(&profile("gemini", false), blocked.to_string().as_bytes(), 1).is_err(),
        "safety block",
    )?;
    Ok(())
}
