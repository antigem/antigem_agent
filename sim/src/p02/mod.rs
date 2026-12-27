use super::*;
use antigem_contract::*;
use antigem_engine::{Frame, Request};
use antigem_providers::{chat::Decoder, plan::*, privacy::Privacy};
mod recovery;
mod wire;
const STREAM: &str = include_str!("../../cases/chat.sse");
const SIMPLE: &str = include_str!("../../cases/chat.json");
const KEY: &str = "synthetic-vault-value";

fn request(p: &Profile) -> Request {
    Request {
        text: "hello".into(),
        profile_revision: p.revision,
        tools: vec![],
        pairs: vec![],
    }
}
fn plan(p: &Profile, r: &Request, guard: &Privacy) -> Result<Plan> {
    Preparation {
        privacy: guard,
        schemas: &Default::default(),
        grant_generation: 9,
        now: 0,
        credential_version: p.credential.as_ref().map(|_| 5),
    }
    .prepare(p, r)
}
pub(super) fn run(case: &Case, seed: u64, obs: &mut Observed) -> Check {
    match case.id.as_str() {
        "preview" => preview(obs),
        "chat-splits" => splits(obs),
        "api-recovery" => recovery::run(case, seed, obs),
        "chat-first-turn" => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(wire::conversation(obs)),
        "http-peer" => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(wire::run(case, obs)),
        _ => Err("missing case".into()),
    }
}
fn preview(o: &mut Observed) -> Check {
    let mut p = Profile::preset(
        Preset::Blank,
        "https://model.invalid/v1/chat/completions".into(),
        "fixture".into(),
    );
    let mut guard = Privacy::default();
    guard.register(KEY.into()).unwrap();
    p.stream = false;
    p.sources.push(Source {
        id: "guide".into(),
        kind: SourceKind::Project,
        required: true,
        enabled: true,
        text: None,
        revision: 2,
    });
    let r = request(&p);
    let frozen = plan(&p, &r, &guard).unwrap();
    o.check(
        frozen.body().unwrap()
            == r#"{"messages":[{"content":"hello","role":"user"}],"model":"fixture"}"#,
        "minimal blank body",
    )?;
    o.check(
        frozen.check(8, 0) == Err(Error::Denied) && frozen.check(9, 300000) == Err(Error::Expired),
        "stale previews rejected",
    )?;
    p.preset = Preset::Coding;
    o.check(
        matches!(plan(&p, &r, &guard), Err(Error::Unavailable)),
        "missing include",
    )?;
    p.sources[0].text = Some("do not promote".into());
    p.sources.push(p.sources[0].clone());
    o.check(
        matches!(plan(&p, &r, &guard), Err(Error::RequestConflict)),
        "conflicting source",
    )?;
    p.sources.pop();
    p.base = Some("private instruction".into());
    let a = plan(&p, &r, &guard).unwrap();
    let updated = p.revise(|p| p.sources[0].enabled = false).unwrap();
    let b = plan(&updated, &request(&updated), &guard).unwrap();
    o.check(
        updated.revision == 2
            && !b.body().unwrap().contains("promote")
            && a.body()
                .unwrap()
                .contains(r#""do not promote","role":"user""#)
            && matches!(plan(&updated, &r, &guard), Err(Error::RevisionConflict)),
        "role and revision pin",
    )?;
    let mut sensitive = r.clone();
    sensitive.text = format!("private {KEY} and Bearer abcdefghijklmnop");
    let redacted = serde_json::to_string(&plan(&p, &sensitive, &guard).unwrap()).unwrap();
    o.check(
        !redacted.contains(KEY) && !redacted.contains("abcdef") && redacted.contains("redacted"),
        "outbound and preview redaction",
    )?;
    for k in [
        "Authorization",
        "HOST",
        "transfer-Encoding",
        "content-length",
        "x-api-key",
        "proxy-authorization",
    ] {
        p.headers.insert(k.into(), "bad".into());
        o.check(plan(&p, &r, &guard).is_err(), "reserved header")?;
        p.headers.clear();
    }
    p.headers.insert("x-org".into(), "t".into());
    p.headers.insert("X-Org".into(), "u".into());
    o.check(plan(&p, &r, &guard).is_err(), "case insensitive duplicate")?;
    p.headers.clear();
    for url in [
        "https://bad@target.invalid",
        "https://target.invalid/?key=bad",
        "http://public.invalid",
        "https://x.invalid:99999/",
        "https://a.invalid/../b",
        "https://a.invalid/#secret",
    ] {
        o.check(destination(url).is_err(), "forbidden destination")?;
    }
    p.context_tokens = p.output_reserve + 1;
    o.check(
        matches!(plan(&p, &r, &guard), Err(Error::Budget)),
        "reserve enforced",
    )
}
fn decode_chunks(bytes: &[u8], split: usize, stream: bool) -> Result<Vec<Frame>> {
    let mut guard = Privacy::default();
    guard.register(KEY.into())?;
    let mut decoder = Decoder::new(stream, 4 << 20, guard);
    let mut frames = decoder.feed(&bytes[..split])?.frames;
    frames.extend(decoder.feed(&bytes[split..])?.frames);
    frames.extend(decoder.finish()?.frames);
    Ok(frames)
}
fn splits(o: &mut Observed) -> Check {
    for (s, stream) in [(STREAM, true), (SIMPLE, false)] {
        let bytes = s.as_bytes();
        for i in 0..=bytes.len() {
            let frames = decode_chunks(bytes, i, stream).map_err(|_| format!("split {i}"))?;
            if frames
                .iter()
                .filter(|f| {
                    matches!(
                        f,
                        Frame::Usage {
                            input: 10,
                            output: 8
                        }
                    )
                })
                .count()
                != 1
                || !frames
                    .iter()
                    .any(|f| matches!(f,Frame::Text(t) if t=="Hi 🌱\n"))
            {
                return Err(format!("usage/text {i}"));
            }
            match frames.last() {
                Some(Frame::Calls(c))
                    if stream
                        && c.len() == 2
                        && c[0].id.as_str() == "read-1"
                        && c[0].arguments == json!({"path":"a"})
                        && c[1].id.as_str() == "read-2"
                        && c[1].arguments == json!({"path":"b"}) => {}
                Some(Frame::Done) if !stream => {}
                _ => return Err(format!("terminal {i}")),
            }
        }
        o.check(true, "all byte splits matched")?;
    }
    for ending in ["\r", "\r\n"] {
        let normalized = STREAM.replace('\n', ending);
        o.check(
            decode_chunks(normalized.as_bytes(), 1, true).is_ok(),
            "line endings",
        )?;
    }
    for bad in [
        STREAM.replace("read-2", "read-1"),
        STREAM.replace("data: [DONE]\n\n", ""),
        STREAM.replace("th\\", "zz"),
        STREAM.replace("tool_calls\"}]", "stop\"}]"),
        STREAM.replace("data: [DONE]", "data: {"),
        STREAM.replace("\"index\":0", "\"index\":33"),
    ] {
        o.check(
            decode_chunks(bad.as_bytes(), 0, true).is_err(),
            "malformed or incomplete stream",
        )?;
    }
    for bad in [r#"{"a":1,"a":2}"#, r#"[{"nested":1,"nested":2}]"#] {
        o.check(
            antigem_providers::json::parse(bad.as_bytes()).is_err(),
            "duplicate JSON argument",
        )?;
    }
    let secret = "data: {\"choices\":[{\"delta\":{\"content\":\"synthetic-vault-\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"value\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
    let frames = decode_chunks(secret.as_bytes(), 27, true).unwrap();
    o.check(
        !serde_json::to_string(&frames).unwrap().contains(KEY)
            && matches!(frames.first(),Some(Frame::Text(s)) if s=="[redacted]"),
        "split secret withheld",
    )?;
    let mut decoder = Decoder::new(false, 2, Privacy::default());
    o.check(
        decoder.feed(b"abc").is_err() && decoder.finish().is_err(),
        "bounded decoder",
    )?;
    o.metrics = json!({"byte_splits":STREAM.len()+SIMPLE.len()+2});
    Ok(())
}
