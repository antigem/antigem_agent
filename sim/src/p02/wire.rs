use super::*;
use antigem_native::http::*;
use antigem_providers::recovery::{Delivery, Hint};
use std::{sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::mpsc,
};

const PLAIN: &str = r#"{"messages":[{"content":"hello","role":"user"}],"model":"fixture"}"#;
const SSE: &str = r#"{"messages":[{"content":"hello","role":"user"}],"model":"fixture","stream":true,"stream_options":{"include_usage":true}}"#;
async fn peer(listener: TcpListener, mode: &str, stream: bool) -> Check {
    let (mut socket, addr) = listener.accept().await.map_err(|_| "accept")?;
    if !addr.ip().is_loopback() {
        return Err("nonlocal address".into());
    }
    let mut request = vec![];
    let expected = if stream { SSE } else { PLAIN };
    loop {
        let byte = socket.read_u8().await.map_err(|_| "short request")?;
        request.push(byte);
        if request.len() > 8192 {
            return Err("oversize".into());
        }
        if request.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let header = String::from_utf8(request).map_err(|_| "non UTF-8")?;
    let mut expected_headers = vec![
        format!("host: {}", listener.local_addr().unwrap()),
        "content-type: application/json".into(),
        format!("authorization: Bearer {KEY}"),
        format!("content-length: {}", expected.len()),
        format!(
            "accept: {}",
            if stream {
                "text/event-stream"
            } else {
                "application/json"
            }
        ),
    ];
    let mut lines = header.lines();
    if lines.next() != Some("POST /v1/chat/completions HTTP/1.1") {
        return Err("wrong endpoint".into());
    }
    let mut headers: Vec<_> = lines.filter(|s| !s.is_empty()).map(str::to_owned).collect();
    headers.sort();
    expected_headers.sort();
    if headers != expected_headers {
        return Err("header mismatch".into());
    }
    let mut received = vec![0; expected.len()];
    socket
        .read_exact(&mut received)
        .await
        .map_err(|_| "short body")?;
    if received != expected.as_bytes() {
        return Err("body mismatch".into());
    }
    let (status, body) = match mode {
        "stream" => (200, STREAM),
        "plain" => (200, SIMPLE),
        "invalid" => (200, "{}"),
        "401" => (401, KEY),
        "429" => (429, "rate"),
        "500" => (500, "provider"),
        "quota" => (429, r#"{"error":{"code":"insufficient_quota"}}"#),
        "redirect" => (307, ""),
        "oversize" => (200, SIMPLE),
        "lost" => return Ok(()),
        "stall" | "cancel" => (200, ": open\n\n"),
        _ => return Err("unexpected script".into()),
    };
    let extra = match mode {
        "redirect" => "Location: https://never.invalid/\r\n",
        "429" => "Retry-After: 12\r\n",
        _ => "",
    };
    let n = if matches!(mode, "cancel" | "stall") {
        5000
    } else {
        body.len()
    };
    let head = format!(
        "HTTP/1.1 {status} test\r\n{extra}Content-Length: {n}\r\nConnection: close\r\n\r\n"
    );
    socket
        .write_all(head.as_bytes())
        .await
        .map_err(|_| "reply headers")?;
    for chunk in body.as_bytes().chunks(3) {
        if socket.write_all(chunk).await.is_err() {
            if matches!(mode, "oversize" | "cancel") {
                break;
            }
            return Err("unexpected disconnect".into());
        }
    }
    if matches!(mode, "cancel" | "stall") && socket.read_u8().await.is_ok() {
        return Err("additional bytes after cancellation".into());
    }
    Ok(())
}
pub(super) async fn run(case: &Case, o: &mut Observed) -> Check {
    for (mode, expected) in [
        ("plain", None),
        ("stream", None),
        ("invalid", Some(Error::Protocol)),
        ("401", Some(Error::Authentication)),
        ("429", Some(Error::RateLimited)),
        ("500", Some(Error::Protocol)),
        ("quota", Some(Error::Budget)),
        ("redirect", Some(Error::Denied)),
        ("oversize", Some(Error::TooLarge)),
        ("lost", Some(Error::Interrupted)),
        ("cancel", Some(Error::Cancelled)),
        ("stall", Some(Error::Timeout)),
    ] {
        o.schedule.push(mode.into());
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|_| "loopback")?;
        let url = format!(
            "http://{}/v1/chat/completions",
            listener.local_addr().unwrap()
        );
        let mut p = Profile::preset(Preset::Blank, url.clone(), "fixture".into());
        p.stream = matches!(mode, "stream" | "cancel" | "stall");
        if mode == "stall" {
            p.recovery.first_event_timeout_ms = Some(250);
            p.recovery.slow_warning_ms = Some(40);
        }
        if mode == "oversize" {
            p.max_response_bytes = 8
        }
        let mut vault = EphemeralVault::default();
        vault
            .set(p.scope().unwrap().unwrap(), 5, KEY.into())
            .unwrap();
        let client = Client::new(Arc::new(vault), Privacy::default());
        let (tx, mut rx) = mpsc::channel(1);
        let id = RequestId::new("wire").unwrap();
        let prepared = plan(&p, &request(&p), &Privacy::default()).unwrap();
        if prepared.endpoint() != url {
            return Err("destination changed".into());
        }
        let mut notices = Vec::new();
        let run = client.run(
            prepared.authorize(9, 0).unwrap(),
            &id,
            9,
            3,
            &mut rx,
            |notice| {
                if mode == "cancel" && matches!(notice, Notice::Response { .. }) {
                    tx.try_send(Control::Cancel).unwrap();
                }
                notices.push(notice);
                Ok(())
            },
        );
        let (result, checked) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(run, peer(listener, mode, p.stream))
        })
        .await
        .map_err(|_| format!("timeout {mode}"))?;
        checked?;
        o.requests += 1;
        let outcome = result.map_err(|e| format!("{mode} {e}"))?;
        if outcome.error != expected {
            return Err(format!("unexpected {mode} error {:?}", outcome.error));
        }
        o.check(
            outcome.attempts == 1 && !notices.iter().any(|n| matches!(n, Notice::Retry { .. })),
            "exactly one dispatch",
        )?;
        o.check(
            !format!("{notices:?}").contains(KEY),
            "credential absent from events",
        )?;
        if expected.is_none() {
            o.check(
                outcome.delivery == Delivery::Accepted
                    && notices
                        .iter()
                        .any(|n| matches!(n,Notice::Frame(Frame::Text(t)) if t=="Hi 🌱\n")),
                "success and text",
            )?;
            o.check(
                notices
                    .iter()
                    .filter(|n| matches!(n, Notice::Frame(Frame::Usage { .. })))
                    .count()
                    == 1,
                "one usage settlement",
            )?;
        } else {
            o.check(
                outcome.delivery == Delivery::Unknown
                    && !notices
                        .iter()
                        .any(|n| matches!(n, Notice::Frame(Frame::Calls(_)))),
                "uncertain send, no executable calls",
            )?;
        }
        if mode == "stall" {
            o.check(
                notices.iter().any(|n| matches!(n, Notice::Slow { .. }))
                    && notices.iter().any(|n| {
                        matches!(
                            n,
                            Notice::Timeout(antigem_providers::recovery::Stage::FirstEvent)
                        )
                    }),
                "heartbeat deadline and warning",
            )?;
        }
        if mode == "429" {
            o.check(
                notices.iter().any(|n| {
                    matches!(
                        n,
                        Notice::Response {
                            hint: Hint::Delay(12000),
                            ..
                        }
                    )
                }),
                "wire Retry-After",
            )?
        }
        if mode == "stream" {
            o.check(
                notices
                    .iter()
                    .any(|n| matches!(n,Notice::Frame(Frame::Calls(c)) if c.len()==2)),
                "interleaved calls",
            )?
        }
        if mode == "plain" {
            let mut changed = p.clone();
            changed.endpoint.push_str("/other");
            let changed_plan = plan(&changed, &request(&changed), &Privacy::default()).unwrap();
            o.check(
                matches!(
                    client
                        .run(
                            changed_plan.authorize(9, 0).unwrap(),
                            &id,
                            9,
                            1,
                            &mut rx,
                            |_| Ok(())
                        )
                        .await,
                    Err(Error::Authentication)
                ),
                "no credential inheritance",
            )?;
            let rotated = Preparation {
                privacy: &Privacy::default(),
                schemas: &Default::default(),
                grant_generation: 9,
                now: 0,
                credential_version: Some(6),
            }
            .prepare(&p, &request(&p))
            .unwrap();
            o.check(
                matches!(
                    client
                        .run(
                            rotated.authorize(9, 0).unwrap(),
                            &id,
                            9,
                            1,
                            &mut rx,
                            |_| Ok(())
                        )
                        .await,
                    Err(Error::Authentication)
                ),
                "secret rotation invalidates preview",
            )?;
        }
    }
    o.check(
        case.expect["requests"] == o.requests,
        "exact received count",
    )
}

/// The dialect is exercised on all three requests. Only the file adapter is
/// synthetic here. The expected JSON is written independently of the codec.
pub(super) async fn conversation(o: &mut Observed) -> Check {
    use antigem_engine::{Call, Clock, Memory, Review, Session, State, Tools};
    let f: Value = serde_json::from_str(include_str!("../../cases/turn.json")).unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let mut p = Profile::preset(
        Preset::Coding,
        format!("http://{}/chat", listener.local_addr().unwrap()),
        "fixture".into(),
    );
    p.credential = None;
    p.stream = true;
    p.revision = 7;
    p.base = Some("Request small changes.".into());
    let actor = ActorId::new("tester").unwrap();
    let binding = Binding {
        thread_id: ThreadId::new("thread").unwrap(),
        session_id: SessionId::new("session").unwrap(),
        host: HostId::new("desktop").unwrap(),
        workspace: WorkspaceId::new("sample").unwrap(),
        provider: p.provider.clone(),
        account: p.account.clone(),
        profile: p.id.clone(),
        owner_generation: 9,
    };
    let mut session = Session::new(
        Memory::new(9, 4 << 20),
        binding.clone(),
        actor.clone(),
        vec!["read_file".into(), "apply_patch".into()],
        3,
    )
    .unwrap();
    let mut cmd = Command {
        schema_version: 1,
        client_request_id: RequestId::new("send").unwrap(),
        expected_owner_generation: 9,
        thread_id: binding.thread_id,
        session_id: binding.session_id,
        action: Action::Send {
            profile_revision: 7,
            text: f["text"].as_str().unwrap().into(),
        },
    };
    let mut clock = Clock::default();
    let run_id = session.submit(&actor, &cmd, clock).unwrap().run_id;
    let client = Client::new(Arc::new(EphemeralVault::default()), Privacy::default());
    let schemas = std::collections::BTreeMap::from([
        (
            "read_file".into(),
            json!({"name":"read_file","parameters":{"type":"object"}}),
        ),
        (
            "apply_patch".into(),
            json!({"name":"apply_patch","parameters":{"type":"object"}}),
        ),
    ]);
    let mut expected = json!({"model":"fixture","stream":true,"stream_options":{"include_usage":true},
        "messages":[{"role":"system","content":"Request small changes."},{"role":"user","content":f["text"]}],
        "tools":[{"type":"function","function":{"name":"read_file","parameters":{"type":"object"}}},
        {"type":"function","function":{"name":"apply_patch","parameters":{"type":"object"}}}]});
    let mut file = "max_attempts=2\n".to_string();
    struct Reviewer;
    impl Tools for Reviewer {
        fn review(&mut self, c: &Call) -> Review {
            match c.name.as_str() {
                "read_file" => Review::Read,
                "apply_patch" => Review::Confirm("2 -> 3".into()),
                _ => Review::Deny,
            }
        }
    }
    for step in 0..3 {
        let prep = Preparation {
            privacy: &Privacy::default(),
            schemas: &schemas,
            grant_generation: 9,
            now: client.now(),
            credential_version: None,
        };
        let plan = prep
            .prepare(&p, session.request().ok_or("missing continuation")?)
            .map_err(|e| e.to_string())?;
        let call = if step == 0 { &f["read"] } else { &f["patch"] };
        let frames = if step == 2 {
            vec![
                json!({"choices":[{"delta":{"content":"Changed to 3. No commands ran."},"finish_reason":"stop"}]}),
            ]
        } else {
            let args = call["arguments"].to_string();
            let (a, b) = args.split_at(3);
            vec![
                json!({"choices":[{"delta":{"tool_calls":[{"id":call["id"],"index":0,"type":"function","function":{"name":call["name"],"arguments":a}}]}}]}),
                json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":b}}]},"finish_reason":"tool_calls"}]}),
            ]
        };
        let mut response = frames
            .iter()
            .map(|v| format!("data: {v}\n\n"))
            .collect::<String>();
        response.push_str("data: {\"choices\":[],\"usage\":{\"prompt_tokens\":8,\"completion_tokens\":2}}\n\ndata: [DONE]\n\n");
        let peer = async {
            let (mut socket, _) = listener.accept().await.map_err(|_| "accept")?;
            let mut head = vec![];
            while !head.ends_with(b"\r\n\r\n") {
                if head.len() > 8192 {
                    return Err("header size");
                }
                head.push(socket.read_u8().await.map_err(|_| "request")?);
            }
            let head = String::from_utf8(head).map_err(|_| "headers")?;
            if !head.starts_with("POST /chat HTTP/1.1") || head.contains("authorization:") {
                return Err("route");
            }
            let size: usize = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length: ")?.parse().ok())
                .ok_or("length")?;
            if size > 65536 {
                return Err("body size");
            }
            let mut body = vec![0; size];
            socket.read_exact(&mut body).await.map_err(|_| "body")?;
            if serde_json::from_slice::<Value>(&body).map_err(|_| "body decode")? != expected {
                return Err("request mismatch");
            }
            let bytes = format!(
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{response}",
                response.len()
            );
            socket
                .write_all(bytes.as_bytes())
                .await
                .map_err(|_| "response")
        };
        let mut observer = TurnObserver::default();
        let (_tx, mut rx) = mpsc::channel(1);
        let request_id = RequestId::new(format!("step-{step}")).unwrap();
        let run = client.run(
            plan.authorize(9, client.now()).unwrap(),
            &request_id,
            9,
            1,
            &mut rx,
            |n| {
                clock.advance(1);
                observer.apply(&mut session, &n, clock)
            },
        );
        let (result, checked) =
            tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(run, peer) })
                .await
                .map_err(|_| "coding timeout")?;
        checked?;
        o.check(
            result.map_err(|e| e.to_string())?.error.is_none(),
            "accepted exact request",
        )?;
        o.requests += 1;
        if step == 2 {
            break;
        }
        session.review(&mut Reviewer, clock).unwrap();
        if step == 1 {
            let State::Waiting(decision_id) = session.state() else {
                return Err("missing consent".into());
            };
            o.check(file == "max_attempts=2\n", "unchanged during approval")?;
            cmd.client_request_id = RequestId::new("change").unwrap();
            cmd.action = Action::Decide {
                run_id: run_id.clone(),
                decision_id,
                allow: true,
            };
            session.submit(&actor, &cmd, clock).unwrap();
        }
        let permit = session.begin(clock).unwrap();
        o.check(json!(permit.call()) == *call, "provider ID and arguments")?;
        let content = if step == 0 {
            o.reads += 1;
            format!("{file}v2")
        } else {
            o.check(permit.approved(clock), "fresh decision")?;
            o.writes += 1;
            file = "max_attempts=3\n".into();
            "applied".into()
        };
        session
            .finish(permit, Status::Success, content, None, clock)
            .unwrap();
        let messages = expected["messages"].as_array_mut().unwrap();
        messages.push(json!({"role":"assistant","tool_calls":[{"id":call["id"],"type":"function","function":{"name":call["name"],"arguments":call["arguments"].to_string()}}]}));
        messages.push(json!({"role":"tool","tool_call_id":call["id"],"content":if step==0{"max_attempts=2\nv2"}else{"applied"}}));
    }
    o.check(
        session.state() == State::Finished
            && o.requests == 3
            && o.reads == 1
            && o.writes == 1
            && file == "max_attempts=3\n"
            && session
                .store()
                .events()
                .iter()
                .filter(|e| matches!(e.data, Data::UsageObserved { .. }))
                .count()
                == 3,
        "three settlements and one edit",
    )
}
