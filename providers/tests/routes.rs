use antigem_contract::*;
use antigem_engine::Request;
use antigem_providers::{editor::*, plan::*, privacy::Privacy, wire::decode::Decoder};
use serde_json::json;
use std::collections::BTreeMap;
fn prepare(p: &Profile) -> Result<Plan> {
    Preparation {
        privacy: &Privacy::default(),
        schemas: &BTreeMap::new(),
        grant_generation: 1,
        now: 0,
        credential_version: Some(1),
    }
    .prepare(
        p,
        &Request {
            text: "text".into(),
            profile_revision: p.revision,
            tools: vec![],
            pairs: vec![],
        },
    )
}
fn base() -> Profile {
    Profile::preset(
        Preset::Coding,
        "https://endpoint.invalid/path/{model}".into(),
        "id".into(),
    )
}
#[test]
fn url_and_auth_fences() {
    let mut a = base();
    a.route.query.insert("tenant".into(), "a?b&c".into());
    assert!(
        prepare(&a)
            .unwrap()
            .endpoint()
            .ends_with("tenant=a%3Fb%26c")
    );
    for name in [
        "host",
        "authorization",
        "cOnNeCtion",
        "transfer-encoding",
        "cookie",
        "x-amz-date",
        "anthropic-version",
        "content-length",
        "bad\nheader",
    ] {
        let mut b = a.clone();
        b.route.auth = Auth::Header { name: name.into() };
        assert!(b.validate().is_err());
    }
    a.route.auth = Auth::Query {
        name: "tenant".into(),
    };
    assert!(prepare(&a).is_err());
    a.route.auth = Auth::Bearer;
    for bad in [
        "http://outside.invalid/",
        "https://name@other.invalid/",
        "https://{tenant}.invalid/",
        "https://e.invalid/{unknown}",
        "https://e.invalid/../op",
        "https://e.invalid/#secret",
    ] {
        a.endpoint = bad.into();
        assert!(a.validate().is_err());
    }
}
#[test]
fn reject_undeclared_cost_and_privilege() {
    let mut p = base();
    for (field, v) in [
        ("model", json!("x")),
        ("tools", json!([])),
        ("web_search_options", json!({})),
        ("n", json!(3)),
        ("max_completion_tokens", json!(999999)),
        ("temperature", json!("high")),
        ("previous_response_id", json!("receipt")),
    ] {
        p.route.overlays = vec![Patch::Add {
            path: format!("/{field}"),
            value: v,
        }];
        assert!(prepare(&p).is_err());
    }
    let rates = Price {
        version: 1,
        currency: "USD".into(),
        input: u64::MAX,
        output: u64::MAX,
        cached: None,
        cache_write: None,
    };
    assert!(
        rates
            .micros(Units {
                input: u64::MAX,
                output: u64::MAX,
                ..Default::default()
            })
            .is_err()
    );
    assert!(
        rates
            .micros(Units {
                input: 3,
                cached: 4,
                ..Default::default()
            })
            .is_err()
    );
}
#[test]
fn data_only_patches_fail_closed() {
    let mut body = json!({"a/b":{"~":[1,2]}});
    Patch::Replace {
        path: "/a~1b/~0/0".into(),
        value: json!(null),
    }
    .apply(&mut body)
    .unwrap();
    assert_eq!(body["a/b"]["~"], json!([null, 2]));
    for path in [
        "/a~1b/~0/00",
        "/a~1b/~0/-",
        "/a~1b/~0/3",
        "/a~1b/~2",
        "relative",
        "",
    ] {
        assert!(
            Patch::Remove { path: path.into() }
                .apply(&mut body)
                .is_err()
        )
    }
}
#[test]
fn unexpected_terminal_and_ordered_fragments() {
    let mut p = base();
    p.route.dialect = Dialect::Responses;
    let mut decoder = Decoder::for_profile(&p, Some(1), Privacy::default()).unwrap();
    decoder.feed(b"data: {\"type\":\"response.output_text.delta\",\"sequence_number\":0,\"delta\":\"a\"}\n\n").unwrap();
    assert!(decoder.feed(b"data: {\"type\":\"response.output_text.delta\",\"sequence_number\":0,\"delta\":\"b\"}\n\n").is_err());
    assert!(decoder.finish().is_err());
    p.route.dialect = Dialect::Messages;
    let mut decoder = Decoder::for_profile(&p, Some(1), Privacy::default()).unwrap();
    assert!(
        decoder
            .feed(b"data: {\"type\":\"message_stop\"}\n\n")
            .is_err()
    );
}

#[test]
fn no_authority_from_a_preview() {
    let mut p = base();
    p.route.preview_only = true;
    assert!(matches!(
        prepare(&p).unwrap().authorize(1, 0),
        Err(Error::Denied)
    ));
    p.route.preview_only = false;
    p.route.compatibility_fields.insert("vendor_options".into());
    p.route.overlays.push(Patch::Add {
        path: "/vendor_options".into(),
        value: json!({"nested":{"tools":[{"type":"web_search"}]}}),
    });
    assert!(matches!(prepare(&p), Err(Error::Denied)));
}
#[test]
fn gemini_omitted_ids_do_not_collide_across_steps() {
    let mut p = base();
    p.route.dialect = Dialect::Gemini;
    p.stream = false;
    let mut request = Request {
        text: "question".into(),
        profile_revision: 1,
        tools: vec![],
        pairs: vec![],
    };
    let value=br#"{"candidates":[{"finishReason":"STOP","content":{"parts":[{"functionCall":{"name":"read_file","args":{"path":"x"}}}]}}]}"#;
    let mut prior = antigem_providers::wire::Continuation::default();
    for i in 0..3 {
        let prepared = Preparation {
            privacy: &Privacy::default(),
            schemas: &Default::default(),
            grant_generation: 1,
            now: 0,
            credential_version: Some(1),
        }
        .with_options(
            &p,
            &request,
            &antigem_engine::budget::Budget::process(),
            None,
            None,
            Some(&prior),
        )
        .unwrap();
        assert!(!prepared.body().unwrap().contains("gem-local-"));
        let mut d = Decoder::for_plan(&prepared, Privacy::default());
        d.feed(value).unwrap();
        let decoded = d.finish_with_details().unwrap();
        let Some(antigem_engine::Frame::Calls(calls)) = decoded.batch.frames.last() else {
            panic!()
        };
        assert_eq!(calls[0].id.as_str(), format!("gem-local-{i}"));
        prior.extend(decoded.continuation).unwrap();
        request.pairs.push(antigem_engine::Pair {
            call: calls[0].clone(),
            status: Status::Success,
            content: "done".into(),
        });
    }
}

#[test]
fn screenable_permission_view_preserves_payload_and_describes_injected_headers() {
    let mut p = base();
    p.headers.insert("x-revision".into(), "v1".into());
    for auth in [
        Auth::Bearer,
        Auth::Header {
            name: "x-api-key".into(),
        },
        Auth::Query {
            name: "access".into(),
        },
    ] {
        p.route.auth = auth.clone();
        let plan = prepare(&p).unwrap();
        let text = plan.approval_text(128 << 10).unwrap();
        Privacy::default().require_clean(&text).unwrap();
        assert!(plan.approval_text(8).is_err());
        let view: serde_json::Value = decode(text.as_bytes()).unwrap();
        assert_eq!(view["body"], plan.body().unwrap());
        assert_eq!(view["headers"]["x-revision"], "v1");
        match auth {
            Auth::Bearer => {
                assert_eq!(
                    view["host_header"],
                    json!({"name":"authorization","scheme":"bearer"})
                );
                assert_eq!(plan.headers()["authorization"], "Bearer [host credential]");
            }
            Auth::Query { .. } => assert_eq!(view["manifest"]["query_credential"], "access"),
            _ => assert_eq!(
                view["host_header"],
                json!({"name":"x-api-key","scheme":"credential"})
            ),
        }
    }
    p.headers.insert("authorization".into(), "fake".into());
    assert!(prepare(&p).is_err());
}
