use super::*;
use antigem_providers::editor::escape;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::Mutex};
use tokio::net::TcpStream;

fn fields(data: &str) -> BTreeMap<&str, &str> {
    data.split('&')
        .map(|kv| kv.split_once('=').unwrap())
        .collect()
}
async fn read(socket: &TcpListener, path: &str) -> (TcpStream, String) {
    let (mut stream, addr) = socket.accept().await.unwrap();
    assert!(addr.ip().is_loopback());
    let mut head = vec![];
    while !head.ends_with(b"\r\n\r\n") {
        head.push(stream.read_u8().await.unwrap());
        assert!(head.len() < 8192)
    }
    let head = String::from_utf8(head).unwrap();
    assert!(head.starts_with(path) && !head.contains(KEY));
    let len = head
        .lines()
        .find_map(|s| s.strip_prefix("content-length: "))
        .unwrap_or("0")
        .parse::<usize>()
        .unwrap();
    assert!(len <= 8192);
    let mut body = vec![0; len];
    stream.read_exact(&mut body).await.unwrap();
    (stream, String::from_utf8(body).unwrap())
}
async fn run_one(test: &'static str, o: &mut Observed) -> Check {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let resource = format!("{base}/mcp");
    let issuer = format!("{base}/issuer");
    let settings = json!({"kind":"http","url":resource,"oauth":{"issuer":issuer,"client_id":"registered","scopes":["notes:read"]}});
    let hub = setup(settings, false);
    let review = Review::new(
        hub.server(&id("test")).unwrap(),
        session(),
        &Privacy::default(),
    )
    .unwrap();
    let opened = Arc::new(Mutex::new(None));
    let approval = review.stamp().to_string();
    let obtain=review.oauth(&approval,|url|{
        assert!(url.starts_with(&format!("{base}/authorize?")));
        let raw=url.split_once('?').unwrap().1;
        let q=fields(raw);
        assert_eq!(q["client_id"],"registered");
        assert_eq!(q["scope"],"notes%3Aread");
        assert_eq!(q["resource"],escape(&resource));
        assert_eq!(q["code_challenge_method"],"S256");
        *opened.lock().unwrap()=Some(q["code_challenge"].to_string());
        let port=q["redirect_uri"].strip_prefix("http%3A%2F%2F127.0.0.1%3A").and_then(|v|v.strip_suffix("%2Fcallback")).unwrap().parse::<u16>().unwrap();
        let state=q["state"].to_owned();
        let iss=if test=="issuer"{"https%3A%2F%2Fwrong.invalid".to_string()}else{escape(&issuer)};
        tokio::spawn(async move{
            let mut callback=TcpStream::connect(("127.0.0.1",port)).await.unwrap();
            let req=format!("GET /callback?state={state}&iss={iss}&code=local-only HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n");
            callback.write_all(req.as_bytes()).await.unwrap();
        });
        Ok(())
    });
    let auth = async {
        let (mut socket, _) = read(&listener, "GET /mcp ").await;
        let scopes = if test == "scope" {
            "admin"
        } else {
            "notes:read"
        };
        let challenge = format!(
            "WWW-Authenticate: Bearer resource_metadata=\"{base}/metadata\", scope=\"{scopes}\"\r\n"
        );
        peer_response(&mut socket, 401, None, &challenge, false).await;
        let (mut socket, _) = read(&listener, "GET /metadata ").await;
        peer_response(
            &mut socket,
            200,
            Some(json!({"resource":resource,"authorization_servers":[issuer]})),
            "",
            false,
        )
        .await;
        let (mut socket, _) = read(
            &listener,
            "GET /.well-known/oauth-authorization-server/issuer ",
        )
        .await;
        peer_response(&mut socket, 404, None, "", false).await;
        let (mut socket, _) =
            read(&listener, "GET /.well-known/openid-configuration/issuer ").await;
        peer_response(&mut socket,200,Some(json!({"issuer":issuer,"code_challenge_methods_supported":["S256"],"authorization_response_iss_parameter_supported":true,
            "authorization_endpoint":format!("{base}/authorize"),"token_endpoint":format!("{base}/token")})),"",false).await;
        if test != "ok" {
            assert!(
                timeout(Duration::from_millis(100), listener.accept())
                    .await
                    .is_err()
            );
            return;
        }
        let (mut socket, raw) = read(&listener, "POST /token ").await;
        let body = fields(&raw);
        assert_eq!(body["code"], "local-only");
        assert_eq!(body["resource"], escape(&resource));
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(body["code_verifier"].as_bytes()));
        assert_eq!(opened.lock().unwrap().as_deref(), Some(challenge.as_str()));
        peer_response(&mut socket,200,Some(json!({"access_token":KEY,"token_type":"Bearer","expires_in":2,"scope":"notes:read"})),"",false).await;
    };
    let ((), token) = timeout(Duration::from_secs(5), async { tokio::join!(auth, obtain) })
        .await
        .map_err(|_| "local authorization timeout")?;
    if test != "ok" {
        return o.check(
            token.is_err(),
            "invalid issuer or excess scope caused no token exchange",
        );
    }
    let peer = review
        .approve(
            &session(),
            &approval,
            Some(token.map_err(|_| "missing grant")?),
            &Budget::process(),
        )
        .map_err(|_| "binding")?;
    let server = id("test");
    let ((), connected) = tokio::join!(
        async {
            for _ in 0..3 {
                let (mut socket, _, request) = peer_request(&listener).await;
                peer_response(&mut socket, 200, Some(reply(&request, true)), "", false).await;
            }
        },
        hub.connect(&server, peer, 1)
    );
    o.check(
        connected.is_ok() && hub.status()[0].health == Health::Ready,
        "resource- and issuer-bound bearer reaches only the selected resource",
    )?;
    let op = intent(&hub, "pending");
    tokio::time::sleep(Duration::from_millis(1100)).await;
    o.check(
        hub.status()[0].health == Health::Offline && hub.invoke(op).await.is_err(),
        "expiry invalidates approved operations",
    )?;
    Ok(())
}
pub(super) async fn run(o: &mut Observed) -> Check {
    for mode in ["issuer", "scope", "ok"] {
        run_one(mode, o).await?
    }
    o.metrics = json!({"simulatedTokenExchanges":1,"rejected":2,"external":0});
    Ok(())
}
