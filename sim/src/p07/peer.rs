use super::*;
use antigem_media::run::{Output, Progress};
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::mpsc,
};
async fn exchange(
    s: &SqlStore,
    listener: &TcpListener,
    p: Prepared,
    expected: &str,
    response: Vec<u8>,
    stop: bool,
    o: &mut Observed,
) -> Check<Output> {
    let address = listener.local_addr().unwrap();
    assert!(
        p.plan()
            .endpoint()
            .starts_with(&format!("http://{address}/"))
    );
    let view = serde_json::to_string(p.plan()).unwrap();
    o.check(
        !view.contains("iVBOR") && !view.contains(PRIVATE),
        "no base64 or metadata in preview",
    )?;
    let decision = grant(&p);
    let job = p
        .approve(s, decision, 0)
        .map_err(|e| format!("grant {e}"))?;
    let client = Client::new(Arc::new(EphemeralVault::default()), Privacy::default());
    let guard = Privacy::default();
    let (tx, mut rx) = mpsc::channel(1);
    let mut progress = vec![];
    let run = job.run(s, &client, &guard, &mut rx, |event| {
        if stop && matches!(event, Progress::Accepted { billed: true, .. }) {
            let _ = tx.try_send(Control::Cancel);
        }
        progress.push(event);
    });
    let peer = async {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut head = vec![];
        while !head.ends_with(b"\r\n\r\n") {
            if head.len() > 8192 {
                return Err("header length");
            }
            head.push(socket.read_u8().await.map_err(|_| "missing request")?);
        }
        let head = std::str::from_utf8(&head).unwrap();
        let n: usize = head
            .lines()
            .find_map(|l| l.strip_prefix("content-length: ")?.parse().ok())
            .ok_or("no length")?;
        if n > 1 << 20 || head.contains("authorization:") {
            return Err("scope mismatch");
        }
        let mut bytes = vec![0; n];
        socket.read_exact(&mut bytes).await.unwrap();
        if bytes
            .windows(PRIVATE.len())
            .any(|b| b == PRIVATE.as_bytes())
        {
            return Err("private metadata");
        }
        if expected == "edit" {
            let raw = String::from_utf8_lossy(&bytes);
            if !head.contains("multipart/form-data; boundary=")
                || !raw.contains("name=\"image\"")
                || !raw.contains("name=\"mask\"")
                || !raw.contains("name=\"model\"\r\n\r\nart")
            {
                return Err("multipart fields");
            }
        } else {
            let v: Value = serde_json::from_slice(&bytes).map_err(|_| "request JSON")?;
            let matches = match expected {
                "generate" | "corrupt" => {
                    v == json!({"model":"art","prompt":"one small sample","n":1,"output_format":"png"})
                }
                "stream" => v["partial_images"] == 1 && v["stream"] == true,
                "hosted" => {
                    v["store"] == false
                        && v["max_tool_calls"] == 1
                        && v["tools"][0]["model"] == "art"
                        && v["model"] == "host"
                }
                "gemini" => {
                    head.starts_with("POST /art ")
                        && v["contents"][0]["parts"][1]["inlineData"]["mimeType"] == "image/png"
                }
                "vision" => v["messages"][0]["content"][1]["image_url"]["url"]
                    .as_str()
                    .is_some_and(|url| url.starts_with("data:image/png;base64,")),
                "async" => {
                    head.starts_with("POST /start ")
                        && v == json!({"model":"art","prompt":"one small sample","client_request_id":"paid"})
                }
                "poll" => head.starts_with("POST /status ") && v == json!({"job_id":"job-1"}),
                _ => false,
            };
            if !matches {
                return Err("unexpected operation");
            }
        }
        let count = response.len() + if stop || expected == "async" { 128 } else { 0 };
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {count}\r\nX-Request-Id: media-{expected}\r\nConnection: close\r\n\r\n"
        );
        socket.write_all(head.as_bytes()).await.unwrap();
        for part in response.chunks(7) {
            socket.write_all(part).await.map_err(|_| "short reply")?;
        }
        if stop {
            let _ = socket.read_u8().await;
        }
        Ok(())
    };
    let (result, check) =
        tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(run, peer) })
            .await
            .map_err(|_| format!("timeout {expected}"))?;
    check.map_err(|s| format!("{expected}: {s}"))?;
    let result = result.map_err(|e| format!("transfer {expected}: {e}"))?;
    o.requests += 1;
    o.schedule
        .push(format!("{expected} {:?}", result.receipt.state));
    o.check(
        progress
            .iter()
            .filter(|e| matches!(e, Progress::Started { .. }))
            .count()
            == 1,
        "one request per approval",
    )?;
    if expected == "stream" {
        o.check(
            progress
                .iter()
                .filter(|e| matches!(e, Progress::Preview { .. }))
                .count()
                == 1,
            "one bounded partial preview",
        )?
    }
    Ok(result)
}
pub(super) async fn routes(s: &SqlStore, o: &mut Observed) -> Check {
    let input = pixels::ingest(s, &image(8, 4, 255)[..], Default::default(), false).unwrap();
    let mask = pixels::ingest(s, &image(8, 4, 0)[..], Default::default(), true).unwrap();
    let raw = STANDARD.encode(image(8, 4, 255));
    for (name, format, mode) in [
        ("generate", Format::Images, Action::Generate),
        ("edit", Format::Images, Action::Edit),
        ("gemini", Format::Gemini, Action::Edit),
        ("vision", Format::ChatVision, Action::Vision),
        ("hosted", Format::Hosted, Action::Generate),
        ("stream", Format::Images, Action::Generate),
        ("corrupt", Format::Images, Action::Generate),
    ] {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let mut p = profile(
            format,
            format!("http://{}/{{model}}", listener.local_addr().unwrap()),
        );
        if name == "stream" {
            p.partial_images = Some(1)
        }
        let request = req(
            name,
            mode,
            (mode != Action::Generate).then_some(&input),
            (name == "edit").then_some(&mask),
        );
        let prepared = request::prepare(s, &p, request.clone(), &Privacy::default(), 0)
            .map_err(|e| format!("prepare {name} {e}"))?;
        let response = match name {
            "gemini" => {
                json!({"candidates":[{"finishReason":"STOP","content":{"parts":[{"inlineData":{"mimeType":"image/png","data":raw}}]}}]})
            }
            "hosted" => {
                json!({"status":"completed","output":[{"type":"image_generation_call","status":"completed","result":raw}]})
            }
            "vision" => json!({"choices":[{"finish_reason":"stop","message":{"content":"blue"}}]}),
            "corrupt" => json!({"data":[{"b64_json":"////"}]}),
            _ => json!({"data":[{"b64_json":raw}],"usage":{"input_tokens":8,"output_tokens":12}}),
        };
        let reply = if name == "stream" {
            format!(
                "data: {}\n\ndata: {}\n\n",
                json!({"type":"image_generation.partial_image","b64_json":raw}),
                json!({"type":"image_generation.completed","b64_json":raw})
            )
            .into_bytes()
        } else {
            response.to_string().into_bytes()
        };
        let result = exchange(s, &listener, prepared, name, reply, false, o).await?;
        if name == "corrupt" {
            o.check(
                result.receipt.state == MediaState::Review && result.images.is_empty(),
                "bad reply held for explicit review",
            )?;
        } else {
            if result.receipt.state != MediaState::Complete {
                return Err(format!("incomplete {name}: {:?}", result.error));
            }
            if mode == Action::Vision {
                o.check(
                    result.text.as_deref() == Some("blue") && result.images.is_empty(),
                    "independent vision response",
                )?
            } else {
                let img = result.images.first().ok_or("no artifact")?;
                o.check(
                    img.width == 8 && img.height == 4 && s.artifact(&img.artifact.id).is_ok(),
                    "stored output dimensions and ownership",
                )?;
            }
        }
        o.check(
            matches!(
                request::prepare(s, &p, request, &Privacy::default(), 0),
                Err(Error::RequestConflict)
            ),
            "consumed identity cannot replay",
        )?;
    }
    let mut published = vec![];
    s.export(&mut published).unwrap();
    let text = String::from_utf8(published).unwrap();
    o.check(
        o.requests == 7 && !text.contains("iVBOR") && !text.contains(PRIVATE),
        "no raw media in transcript",
    )
}
pub(super) async fn jobs(s: SqlStore, root: &Path, o: &mut Observed, cancel: bool) -> Check {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut p = profile(Format::Async, format!("http://{addr}/start"));
    p.status_endpoint = Some(format!("http://{addr}/status"));
    let request = req("paid", Action::Generate, None, None);
    let id = request.id.clone();
    let a = request::prepare(&s, &p, request.clone(), &Privacy::default(), 0).unwrap();
    let first = json!({"job_id":"job-1","state":"pending","billed":true,"charged_micros":20})
        .to_string()
        .into_bytes();
    let paid = exchange(&s, &listener, a, "async", first, cancel, o).await?;
    o.simulated_charges += 1;
    o.check(
        paid.error
            == Some(if cancel {
                Error::Cancelled
            } else {
                Error::Interrupted
            })
            && paid.receipt.billed
            && paid.receipt.charged_micros == Some(20)
            && paid.receipt.outputs.is_empty(),
        "interrupt after acceptance preserves charge and receipt",
    )?;
    let owner = s.actor().clone();
    let session = s.binding().session_id.clone();
    drop(s);
    let db = Database::open(
        &root.join("vault"),
        Budget::new(Default::default()).unwrap(),
    )
    .unwrap();
    let s = db.attach(&owner, &session).unwrap();
    o.check(
        request::prepare(&s, &p, request, &Privacy::default(), 0).is_err(),
        "no second generation",
    )?;
    let mut changed = p.clone();
    changed.account = AccountId::new("other").unwrap();
    o.check(
        request::resume(&s, &changed, &id, &Privacy::default(), 0).is_err(),
        "poll cannot change account",
    )?;
    let next = request::resume(&s, &p, &id, &Privacy::default(), 0).unwrap();
    let final_result=json!({"job_id":"job-1","state":"completed","charged_micros":20,"data":[{"b64_json":STANDARD.encode(image(8,4,255))}]}).to_string().into_bytes();
    let result = exchange(&s, &listener, next, "poll", final_result, false, o).await?;
    o.check(
        result.receipt.state == MediaState::Complete
            && result.receipt.attempts == 1
            && result.receipt.polls == 1
            && result.receipt.charged_micros == Some(20)
            && result.images.len() == 1
            && o.requests == 2
            && o.simulated_charges == 1,
        "exactly one billed generation, one status query",
    )?;
    o.check(
        request::resume(&s, &p, &id, &Privacy::default(), 0).is_err(),
        "no polling of a completed job",
    )
}
