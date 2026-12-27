use antigem_contract::*;
use antigem_engine::{Frame, Request};
use antigem_mcp::prefix::Prefix;
use antigem_providers::{editor::Dialect, plan::*, privacy::Privacy, wire::decode::Decoder};
use serde_json::{Value, json};

fn profile() -> Profile {
    let mut p = Profile::preset(
        Preset::Coding,
        "https://gateway.invalid/chat".into(),
        "fixture".into(),
    );
    p.credential = None;
    p.stream = false;
    p
}
fn plan(p: &Profile, text: &str) -> Plan {
    let request = Request {
        text: text.into(),
        tools: vec![],
        pairs: vec![],
        profile_revision: 1,
    };
    Preparation {
        privacy: &Privacy::default(),
        schemas: &Default::default(),
        grant_generation: 1,
        now: 0,
        credential_version: None,
    }
    .prepare(p, &request)
    .unwrap()
}
#[cfg(unix)]
#[test]
fn spooled_prefix_matches_wire_comparison() {
    use std::{os::unix::fs::FileExt, sync::Arc};
    struct File(std::fs::File);
    impl antigem_providers::payload::Spool for File {
        fn read_exact_at(&self, offset: u64, buf: &mut [u8]) -> Result<()> {
            self.0
                .read_exact_at(buf, offset)
                .map_err(|_| Error::Storage)
        }
    }
    let p = profile();
    let initial = "🌱 \"nested{ ] , \\\\text ".repeat(1600);
    let mut first = plan(&p, &format!("{initial}alpha"));
    let next = plan(&p, &format!("{initial}beta"));
    let bytes = first
        .body()
        .unwrap()
        .bytes()
        .zip(next.body().unwrap().bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let memory = Prefix::capture(&first).unwrap();
    let mut disk = tempfile::tempfile().unwrap();
    first.payload().copy(&mut disk).unwrap();
    first.spill(Arc::new(File(disk))).unwrap();
    assert!(first.body().is_none());
    let frozen = Prefix::capture(&first).unwrap();
    let same = memory.compare(&frozen).unwrap();
    assert_eq!(same.identical_bytes, first.payload().len());
    assert!(same.first_changed.is_none());
    let change = frozen.compare(&Prefix::capture(&next).unwrap()).unwrap();
    assert_eq!(change.identical_bytes, bytes);
    assert_eq!(change.first_changed.as_deref(), Some("message[1]"));
    assert!(
        !String::from_utf8(encode(&change).unwrap())
            .unwrap()
            .contains("nested")
    );
}
#[test]
fn opt_in_cache_marker_and_search_capability() {
    let mut p = profile();
    p.route.dialect = Dialect::Messages;
    let body = |p: &Profile| serde_json::from_str::<Value>(plan(p, "one").body().unwrap()).unwrap();
    assert!(body(&p)["system"][0].get("cache_control").is_none());
    p.route.cache_system = true;
    assert_eq!(
        body(&p)["system"][0]["cache_control"],
        json!({"type":"ephemeral"})
    );
    p.route.dialect = Dialect::Responses;
    assert!(p.validate().is_err());
    p.route.cache_system = false;
    let reply = |execution: &str| json!({"status":"completed","id":"resp","output":[{"type":"tool_search_call","execution":execution,"call_id":"call","arguments":{"query":"hello"}}]});
    let decode = |p: &Profile, execution: &str| {
        let mut decoder = Decoder::for_plan(&plan(p, "one"), Privacy::default());
        decoder.feed(&encode(&reply(execution)).unwrap()).unwrap();
        decoder.finish()
    };
    assert!(decode(&p, "client").is_err());
    p.route.client_search = true;
    assert!(decode(&p, "server").is_err());
    let decoded = decode(&p, "client").unwrap();
    assert!(
        matches!(decoded.frames.last(),Some(Frame::Calls(items)) if items[0].name=="antigem_tool_search")
    );
}
