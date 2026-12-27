use super::*;
use antigem_native::http::*;
use std::{io::Write, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::mpsc,
};
const KEY: &str = "fixture-vault-token";
pub(super) async fn run(o: &mut Observed) -> Check {
    for f in fixtures() {
        let name = f["dialect"].as_str().unwrap();
        for mode in [
            "success",
            "gzip",
            "401",
            "403",
            "429",
            "500",
            "partial",
            "cancel",
            "malformed",
            "limit",
            "lost",
        ] {
            let stream = f["events"].is_array() && mode != "success";
            let mut p = profile(name, stream);
            let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
            let addr = listener.local_addr().unwrap();
            p.endpoint = format!("http://{addr}/v1/{{model}}");
            p.credential = Some(CredentialId::new("synthetic").unwrap());
            p.route.auth = match name {
                "messages" => Auth::Header {
                    name: "x-api-key".into(),
                },
                "gemini" => Auth::Query { name: "key".into() },
                "converse" => Auth::OAuth,
                _ => Auth::Bearer,
            };
            p.route.gzip = mode == "gzip" || mode == "limit";
            if mode == "limit" {
                p.max_response_bytes = 512;
            }
            let mut vault = EphemeralVault::default();
            vault
                .set(p.scope().unwrap().unwrap(), 1, KEY.into())
                .unwrap();
            let plan = prepare(&p).map_err(|e| format!("{name} {mode} {e}"))?;
            if plan.endpoint() != format!("http://{addr}/v1/manual")
                || json!(plan).to_string().contains(KEY)
            {
                return Err("unapproved origin or disclosure".into());
            }
            let client = Client::new(Arc::new(vault), Privacy::default());
            let (tx, mut rx) = mpsc::channel(1);
            let mut log = vec![];
            let id = RequestId::new("test").unwrap();
            let future = client.run(
                plan.authorize(1, 0).unwrap(),
                &id,
                1,
                3,
                &mut rx,
                |notice| {
                    if mode == "cancel" && matches!(notice, Notice::Response { .. }) {
                        tx.try_send(Control::Cancel).unwrap()
                    }
                    log.push(notice);
                    Ok(())
                },
            );
            let expected = body(&f, stream);
            let peer = async {
                let (mut socket, _) = listener.accept().await.map_err(|_| "no connection")?;
                let mut header = vec![];
                while !header.ends_with(b"\r\n\r\n") {
                    if header.len() > 8192 {
                        return Err("header size");
                    }
                    header.push(socket.read_u8().await.map_err(|_| "failed headers")?);
                }
                let text = std::str::from_utf8(&header).map_err(|_| "invalid headers")?;
                let credential = match name {
                    "messages" => {
                        text.contains(&format!("x-api-key: {KEY}\r\n"))
                            && text.contains("anthropic-version: 2023-06-01")
                    }
                    "gemini" => text.starts_with(&format!("POST /v1/manual?key={KEY} HTTP/1.1")),
                    _ => text.contains(&format!("authorization: Bearer {KEY}\r\n")),
                };
                if !credential
                    || text.matches(KEY).count() != 1
                    || !text.starts_with("POST /v1/manual")
                {
                    return Err("credential placement");
                }
                let n: usize = text
                    .lines()
                    .find_map(|s| s.strip_prefix("content-length: ")?.parse().ok())
                    .ok_or("length")?;
                if n > 65536 {
                    return Err("body size");
                }
                let mut content = vec![0; n];
                socket
                    .read_exact(&mut content)
                    .await
                    .map_err(|_| "short body")?;
                if serde_json::from_slice::<Value>(&content).map_err(|_| "invalid JSON")?
                    != expected
                {
                    return Err("unexpected request");
                }
                if mode == "lost" {
                    return Ok(());
                }
                let status = mode.parse::<u16>().unwrap_or(200);
                let mut raw = if status != 200 {
                    f["error"].to_string().into_bytes()
                } else {
                    reply(&f, stream)
                };
                if mode == "partial" {
                    raw.truncate(raw.len() / 2);
                }
                if mode == "malformed" {
                    raw = b"bad\n\n".to_vec();
                }
                if mode == "limit" {
                    raw = vec![b'z'; 128 << 10];
                }
                let mut other = String::new();
                if p.route.gzip {
                    let mut z = flate2::write::GzEncoder::new(vec![], flate2::Compression::fast());
                    z.write_all(&raw).unwrap();
                    raw = z.finish().unwrap();
                    other.push_str("Content-Encoding: gzip\r\n");
                }
                let head = format!(
                    "HTTP/1.1 {status} result\r\n{other}X-Request-Id: accepted-test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    raw.len()
                );
                socket
                    .write_all(head.as_bytes())
                    .await
                    .map_err(|_| "header send")?;
                if mode == "cancel" {
                    let _ = socket.read_u8().await;
                    return Ok(());
                }
                let _ = socket.write_all(&raw).await;
                Ok(())
            };
            let (received, served) =
                tokio::time::timeout(Duration::from_secs(4), async { tokio::join!(future, peer) })
                    .await
                    .map_err(|_| format!("{name} {mode} timeout"))?;
            served.map_err(|msg| format!("{name} {mode} {msg}"))?;
            let result = received.map_err(|e| format!("{name} {mode} {e}"))?;
            if result.attempts != 1 || format!("{log:?}").contains(KEY) {
                return Err("unexpected repeat or credential echo".into());
            }
            if matches!(mode, "success" | "gzip") {
                if result.error.is_some() || !result.usage.is_some_and(|v| v.input == 7) {
                    return Err(format!("{name} {mode} success mismatch {:?}", result.error));
                }
            } else if result.error.is_none()
                || log
                    .iter()
                    .any(|n| matches!(n, Notice::Frame(Frame::Calls(_) | Frame::Done)))
            {
                return Err(format!("{name} {mode} unsafe terminal"));
            }
            o.requests += 1;
            o.schedule.push(format!("{name} {mode} {:?}", result.error));
        }
        o.check(
            true,
            "route success, gzip, limits, cancellation, errors, disconnect and delivery",
        )?;
    }
    o.check(o.requests == 77, "exact dialect transport matrix")
}
