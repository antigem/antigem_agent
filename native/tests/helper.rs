#![cfg(feature = "http-client")]
use antigem_contract::*;
use antigem_engine::Request;
use antigem_native::helper::{Helper, isolated};
use antigem_providers::{
    editor::{Dialect, OperationKind, Patch},
    payload::Spool,
    plan::*,
    privacy::Privacy,
    wire::Continuation,
};
use serde_json::{Value, json};
use std::sync::Arc;
struct Reject;
impl Spool for Reject {
    fn read_exact_at(&self, _: u64, _: &mut [u8]) -> Result<()> {
        panic!("side spool invoked")
    }
}
fn profile() -> Profile {
    let mut p = Profile::preset(
        Preset::Coding,
        "https://peer.invalid/{model}".into(),
        "fixture".into(),
    );
    p.stream = false;
    p.base = Some("private-base".into());
    p.sources.push(Source {
        id: "internal".into(),
        kind: SourceKind::Guidance,
        enabled: true,
        required: true,
        revision: 4,
        text: Some("internal-source".into()),
    });
    p
}
#[test]
fn side_routes_remove_parent_authority_and_do_not_spill() {
    let mut base = profile();
    let guard = Privacy::default();
    let id = SessionId::new("one").unwrap();
    for dialect in [
        Dialect::ChatCompletions,
        Dialect::Responses,
        Dialect::Gemini,
        Dialect::Messages,
        Dialect::Converse,
    ] {
        base.route.dialect = dialect;
        let side = isolated(&base, OperationKind::Side).unwrap();
        assert_ne!(side.scope().unwrap(), base.scope().unwrap());
        let helper = Helper {
            profile: &side,
            privacy: &guard,
            session: &id,
            generation: 5,
            now: 0,
            max_bytes: 16384,
        };
        let preview = helper.prepare("last complete", "question").unwrap();
        let data = preview.plan().body().unwrap();
        assert!(!data.contains("private-base") && !data.contains("internal-source"));
        assert!(data.contains("last complete") && data.contains("question"));
        let body: Value = serde_json::from_str(data).unwrap();
        if matches!(dialect, Dialect::ChatCompletions | Dialect::Responses) {
            assert_eq!(body["store"], false)
        }
        for name in [
            "tools",
            "toolConfig",
            "previous_response_id",
            "conversation",
        ] {
            assert!(body.get(name).is_none())
        }
        let mut plan = preview.plan().clone();
        assert_eq!(plan.spill(Arc::new(Reject)), Err(Error::Denied));
        assert_eq!(plan.check(4, 0), Err(Error::Denied));
        assert_eq!(plan.check(5, 300000), Err(Error::Expired));
    }
}
#[test]
fn reject_fallbacks_tools_and_private_chains() {
    let mut base = profile();
    base.route.overlays.push(Patch::Add {
        path: "/store".into(),
        value: json!(true),
    });
    assert!(isolated(&base, OperationKind::Side).is_err());
    for d in [Dialect::Custom, Dialect::Embeddings] {
        let mut other = profile();
        other.route.dialect = d;
        assert!(isolated(&other, OperationKind::Side).is_err())
    }
    let side = isolated(&profile(), OperationKind::Side).unwrap();
    let mut guard = Privacy::default();
    guard.register("private-credential".into()).unwrap();
    let prep = Preparation {
        privacy: &guard,
        schemas: &Default::default(),
        grant_generation: 2,
        credential_version: Some(1),
        now: 0,
    };
    let mut request = Request {
        text: "question".into(),
        tools: vec!["read_file".into()],
        profile_revision: 1,
        pairs: vec![],
    };
    assert!(matches!(prep.prepare(&side, &request), Err(Error::Denied)));
    request.tools.clear();
    assert!(matches!(
        prep.with_options(
            &side,
            &request,
            &antigem_engine::budget::Budget::process(),
            None,
            None,
            Some(&Continuation::default())
        ),
        Err(Error::Denied)
    ));
    let session = SessionId::new("s").unwrap();
    let helper = Helper {
        profile: &side,
        privacy: &guard,
        session: &session,
        generation: 1,
        now: 0,
        max_bytes: 16384,
    };
    assert!(matches!(
        helper.prepare("private-credential", "text"),
        Err(Error::Denied)
    ));
    assert!(matches!(
        helper.prepare("safe", "password=value"),
        Err(Error::Denied)
    ));
    assert!(matches!(
        helper.prepare(&"x".repeat(MAX_MESSAGE + 1), "text"),
        Err(Error::TooLarge)
    ));
}
