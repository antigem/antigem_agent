use antigem_contract::*;
use antigem_providers::{chat::Decoder, privacy::Privacy, recovery::*};
use std::time::{Duration, SystemTime};

#[test]
fn invalid_limits_and_saturation() {
    for raw in [
        r#"{"max_retries":-1}"#,
        r#"{"max_retries":99999999}"#,
        r#"{"connect_timeout_ms":0}"#,
        r#"{"unknown":true}"#,
        r#"{"attempt_timeout_ms":18446744073709551616}"#,
        r#"{"multiplier":0}"#,
        r#"{"overall_timeout_ms":86400001}"#,
        r#"{"jitter_percent":101}"#,
    ] {
        assert!(
            serde_json::from_str::<Policy>(raw)
                .ok()
                .is_none_or(|p| p.validate().is_err())
        );
    }
    let mut p = Policy {
        jitter_percent: 0,
        ..Default::default()
    };
    assert_eq!(p.delay(u16::MAX, 0), 30000);
    p.backoff = Curve::Linear;
    assert_eq!(p.delay(4, 0), 4000);
    p.backoff = Curve::Fixed;
    assert_eq!(p.delay(4, 0), 1000);
    p.mode = Mode::Off;
    assert_eq!(p.max_attempts(), 1);
    assert_eq!(
        retry_after(
            Some("Thu, 01 Jan 1970 00:00:01 GMT"),
            SystemTime::UNIX_EPOCH + Duration::from_secs(2)
        ),
        Hint::Expired
    );
}
#[test]
fn shared_limits_and_overrides() {
    for (class, expected) in [
        (Class::Rate, Next::Stop(Error::RateLimited)),
        (
            Class::Network,
            Next::Retry {
                at: 9000,
                ask: true,
                refresh: false,
            },
        ),
    ] {
        let p = Policy {
            on_rate_limit: Some(Mode::Off),
            on_network_error: Some(Mode::Ask),
            ..Default::default()
        };
        let mut op = Operation::new(p, 0, 2, 37).unwrap();
        op.start(0).unwrap();
        let mut failure = Failure::new(class, Delivery::Rejected);
        failure.shared_until = 9000;
        assert_eq!(op.failure(failure, 1), expected);
    }
    let mut a = Operation::new(Policy::default(), 0, 1, 1).unwrap();
    assert_eq!(a.start(0), Ok(1));
    assert_eq!(
        a.failure(Failure::new(Class::Network, Delivery::Unsent), 0),
        Next::Stop(Error::Unavailable)
    );
}
#[test]
fn never_execute_after_partial_or_embedded_error() {
    for (raw, expected) in [
        (
            r#"{"error":{"code":"invalid_api_key"}}"#,
            Error::Authentication,
        ),
        (
            r#"{"choices":[{"message":{"tool_calls":[{"type":"function","id":"c","function":{"name":"read","arguments":"{}"}}]},"finish_reason":"stop"}]}"#,
            Error::Protocol,
        ),
        (
            r#"{"choices":[{"message":{"tool_calls":[{"type":"function","id":"c","function":{"name":"read","arguments":"{\"a\":1,\"a\":2}"}}]},"finish_reason":"tool_calls"}]}"#,
            Error::Protocol,
        ),
        (r#"{"choices":[]}"#, Error::Protocol),
    ] {
        let mut d = Decoder::new(false, 4096, Privacy::default());
        d.feed(raw.as_bytes()).unwrap();
        assert_eq!(d.finish().err(), Some(expected));
    }
    let mut d = Decoder::new(true, 4096, Privacy::default());
    d.feed(b"data: {\"choices\":[{\"delta\":{\"content\":\"kept\"}}]}\n\n")
        .unwrap();
    assert!(matches!(&d.partial()[0],antigem_engine::Frame::Text(t) if t=="kept"));
    assert_eq!(d.finish().err(), Some(Error::Interrupted));
}
#[test]
fn strict_stream_size_and_utf8() {
    for data in [
        b"data: \xff\n\n".to_vec(),
        vec![b'a'; (1 << 20) + 1],
        b"data: [DONE]\n\n".to_vec(),
    ] {
        let mut d = Decoder::new(true, 4 << 20, Privacy::default());
        assert!(d.feed(&data).is_err());
        assert!(d.finish().is_err());
    }
}
#[test]
fn secret_records_and_control_codes() {
    let secret = "do-not-print-this";
    let mut d = Decoder::new(true, 4096, Privacy::default());
    let mut frames = Vec::new();
    for text in [
        "-----BEGIN PRIVATE KEY-----\n",
        secret,
        "\n-----END PRIVATE KEY-----\n",
        "after\n",
    ] {
        let event = serde_json::json!({"choices":[{"delta":{"content":text}}]});
        frames.extend(
            d.feed(format!("data: {event}\n\n").as_bytes())
                .unwrap()
                .frames,
        );
    }
    let view = serde_json::to_string(&frames).unwrap();
    assert!(!view.contains(secret) && view.contains("after"));
    let privacy = Privacy::default();
    assert!(
        !privacy
            .clean(r#"{"api_key":"do-not-print-this"}"#)
            .contains(secret)
    );
    assert!(!privacy.clean("text\x1b[0m").contains('\x1b'));
}
