//! Public, pre-registered OAuth client. The owner pins the issuer and upper
//! bound on scopes. The browser owns login. No password, refresh token or
//! third-party application credential is accepted or stored.
use super::*;
use ::http::Request;
use antigem_engine::budget::MIB;
use antigem_providers::{editor::escape, json::parse, plan::destination};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use http_body_util::{BodyExt, Full};
use hyper::{body::Bytes, client::conn::http1};
use hyper_util::rt::TokioIo;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::{Instant, timeout},
};

struct Driver(tokio::task::JoinHandle<()>);
impl Drop for Driver {
    fn drop(&mut self) {
        self.0.abort()
    }
}
struct Response {
    status: u16,
    data: Zeroizing<Vec<u8>>,
    challenge: Option<String>,
}
async fn exchange(url: &str, private: bool, post: Option<String>) -> Result<Response> {
    let uri = destination(url)?;
    let socket = antigem_native::http::dial(url, private).await?;
    let (mut tx, driver) = http1::Builder::new()
        .max_buf_size(32768)
        .handshake(TokioIo::new(socket))
        .await
        .map_err(|_| Error::Protocol)?;
    let _driver = Driver(tokio::spawn(async move {
        let _ = driver.await;
    }));
    let mut req = Request::builder()
        .uri(uri.path())
        .header(
            "host",
            uri.authority().ok_or(Error::InvalidMessage)?.as_str(),
        )
        .header("connection", "close")
        .header("accept", "application/json");
    if post.is_some() {
        req = req
            .method("POST")
            .header("content-type", "application/x-www-form-urlencoded")
    }
    let request = req
        .body(Full::new(Bytes::from(post.unwrap_or_default())))
        .map_err(|_| Error::Protocol)?;
    let response = tx
        .send_request(request)
        .await
        .map_err(|_| Error::Unavailable)?;
    let status = response.status().as_u16();
    if (300..400).contains(&status) {
        return Err(Error::Denied);
    }
    let challenge = super::web::single(response.headers(), "www-authenticate")?.map(str::to_owned);
    let mut body = response.into_body();
    let mut data = Zeroizing::new(Vec::new());
    while let Some(frame) = body.frame().await {
        let bytes = frame
            .map_err(|_| Error::Interrupted)?
            .into_data()
            .map_err(|_| Error::Protocol)?;
        if data.len() + bytes.len() > 65536 {
            return Err(Error::TooLarge);
        }
        data.extend_from_slice(&bytes);
    }
    Ok(Response {
        status,
        data,
        challenge,
    })
}
fn origin(url: &str) -> Result<String> {
    let uri = destination(url)?;
    Ok(format!(
        "{}://{}",
        uri.scheme_str().ok_or(Error::InvalidMessage)?,
        uri.authority().ok_or(Error::InvalidMessage)?
    ))
}
fn params(s: &str) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    let (scheme, mut rest) = s.split_once(' ').ok_or(Error::Protocol)?;
    if !scheme.eq_ignore_ascii_case("Bearer") {
        return Err(Error::Authentication);
    }
    while !rest.is_empty() {
        let (name, other) = rest.trim_start().split_once('=').ok_or(Error::Protocol)?;
        let (value, tail) = if let Some(quoted) = other.trim_start().strip_prefix('"') {
            let (value, tail) = quoted.split_once('"').ok_or(Error::Protocol)?;
            (value, tail)
        } else {
            other.split_at(other.find(',').unwrap_or(other.len()))
        };
        if name.is_empty()
            || value.contains('\\')
            || out
                .insert(name.trim().to_ascii_lowercase(), value.to_owned())
                .is_some()
        {
            return Err(Error::Protocol);
        }
        rest = tail.trim();
        if !rest.is_empty() {
            rest = rest.strip_prefix(',').ok_or(Error::Protocol)?
        }
    }
    Ok(out)
}
fn random() -> Result<Zeroizing<String>> {
    let mut bytes = Zeroizing::new([0; 32]);
    getrandom::fill(&mut *bytes).map_err(|_| Error::Unavailable)?;
    Ok(Zeroizing::new(URL_SAFE_NO_PAD.encode(*bytes)))
}
fn form(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(name, value)| format!("{name}={}", escape(value)))
        .collect::<Vec<_>>()
        .join("&")
}
fn decode_field(field: &str) -> Result<String> {
    let mut bytes = vec![];
    let mut source = field.bytes();
    while let Some(b) = source.next() {
        bytes.push(match b {
            b'%' => {
                let mut digit = || {
                    source
                        .next()
                        .and_then(|c| char::from(c).to_digit(16))
                        .ok_or(Error::Protocol)
                };
                (digit()? * 16 + digit()?) as u8
            }
            b'+' => b' ',
            other => other,
        })
    }
    let value = String::from_utf8(bytes).map_err(|_| Error::Protocol)?;
    if value.chars().any(char::is_control) {
        return Err(Error::Protocol);
    }
    Ok(value)
}
fn callback(
    data: &str,
    authority: &str,
    state: &str,
    issuer: &str,
    require_iss: bool,
) -> Result<Zeroizing<String>> {
    let mut lines = data.split("\r\n");
    let query = lines
        .next()
        .and_then(|s| s.strip_prefix("GET /callback?"))
        .and_then(|s| s.strip_suffix(" HTTP/1.1"))
        .ok_or(Error::Protocol)?;
    let mut hosts = lines
        .filter_map(|s| s.split_once(':'))
        .filter(|(k, _)| k.eq_ignore_ascii_case("host"));
    if !hosts.next().is_some_and(|(_, v)| v.trim() == authority) || hosts.next().is_some() {
        return Err(Error::Denied);
    }
    let mut values = BTreeMap::new();
    for field in query.split('&') {
        let (k, v) = field.split_once('=').ok_or(Error::Protocol)?;
        if values.insert(decode_field(k)?, decode_field(v)?).is_some() {
            return Err(Error::Protocol);
        }
    }
    if !values.get("state").is_some_and(|s| s == state)
        || values.get("iss").map_or(require_iss, |s| s != issuer)
        || values.contains_key("error")
    {
        return Err(Error::Authentication);
    }
    values
        .remove("code")
        .filter(|s| !s.is_empty() && s.len() <= 4096)
        .map(Zeroizing::new)
        .ok_or(Error::Authentication)
}
async fn document(urls: Vec<String>, private: bool) -> Result<Value> {
    for url in urls {
        let reply = exchange(&url, private, None).await?;
        if matches!(reply.status, 404 | 405) {
            continue;
        }
        if reply.status != 200 {
            return Err(Error::Authentication);
        }
        return parse(&reply.data);
    }
    Err(Error::Unsupported)
}
struct Discovery {
    auth: String,
    token: String,
    scopes: String,
    require_iss: bool,
}
async fn discover(resource: &str, private: bool, oauth: &OAuth) -> Result<Discovery> {
    let challenge = exchange(resource, private, None).await?;
    if !matches!(challenge.status, 401 | 403 | 404 | 405) {
        return Err(Error::Authentication);
    }
    let instructions = challenge
        .challenge
        .map(|v| params(&v))
        .transpose()?
        .unwrap_or_default();
    let base = origin(resource)?;
    let path = destination(resource)?
        .path()
        .trim_end_matches('/')
        .to_string();
    let docs = if let Some(url) = instructions.get("resource_metadata") {
        if origin(url)? != base {
            return Err(Error::Denied);
        }
        vec![url.clone()]
    } else {
        let root = format!("{base}/.well-known/oauth-protected-resource");
        if path.is_empty() {
            vec![root]
        } else {
            vec![format!("{root}{path}"), root]
        }
    };
    let prm = document(docs, private).await?;
    if prm["resource"] != resource
        || !prm["authorization_servers"]
            .as_array()
            .is_some_and(|a| a.iter().any(|v| v == &oauth.issuer))
    {
        return Err(Error::WrongBinding);
    }
    let issuer = &oauth.issuer;
    let base = origin(issuer)?;
    let path = destination(issuer)?.path().trim_end_matches('/').to_owned();
    let mut urls = vec![
        format!("{base}/.well-known/oauth-authorization-server{path}"),
        format!("{base}/.well-known/openid-configuration{path}"),
    ];
    if !path.is_empty() {
        urls.push(format!("{base}{path}/.well-known/openid-configuration"))
    }
    let metadata = document(urls, private).await?;
    if metadata["issuer"] != *issuer
        || !metadata["code_challenge_methods_supported"]
            .as_array()
            .is_some_and(|a| a.iter().any(|v| v == "S256"))
    {
        return Err(Error::WrongBinding);
    }
    let endpoint = |k: &str| -> Result<String> {
        let url = metadata[k].as_str().ok_or(Error::Protocol)?;
        if origin(url)? != base {
            return Err(Error::Denied);
        }
        Ok(url.to_string())
    };
    let scopes = if let Some(required) = instructions.get("scope") {
        let subset = required.split_ascii_whitespace().collect::<BTreeSet<_>>();
        if subset.iter().any(|s| !oauth.scopes.contains(*s)) {
            return Err(Error::Denied);
        }
        subset.into_iter().collect::<Vec<_>>().join(" ")
    } else {
        oauth.scopes.iter().cloned().collect::<Vec<_>>().join(" ")
    };
    Ok(Discovery {
        auth: endpoint("authorization_endpoint")?,
        token: endpoint("token_endpoint")?,
        scopes,
        require_iss: metadata["authorization_response_iss_parameter_supported"] == true,
    })
}
impl Review {
    /// The trusted host displays the URL to the owner. It does not follow
    /// redirects, launch an executable, or accept a code from model input.
    pub async fn oauth(
        &self,
        stamp: &str,
        show: impl FnOnce(&str) -> Result<()>,
    ) -> Result<Credential> {
        if stamp != self.stamp {
            return Err(Error::Denied);
        }
        let Endpoint::Http {
            url,
            private_network,
            oauth: Some(oauth),
            ..
        } = &self.server.endpoint
        else {
            return Err(Error::Unsupported);
        };
        let _lease =
            Budget::process().reserve(Kind::Stream, Some(&self.session.binding.session_id), MIB)?;
        let wait = Duration::from_millis(self.server.limits.refresh_ms);
        let d = timeout(wait, discover(url, *private_network, oauth))
            .await
            .map_err(|_| Error::Timeout)??;
        let callback_socket = TcpListener::bind(("127.0.0.1", oauth.callback_port))
            .await
            .map_err(|_| Error::Unavailable)?;
        let addr = callback_socket
            .local_addr()
            .map_err(|_| Error::Unavailable)?
            .to_string();
        let redirect = format!("http://{addr}/callback");
        let verifier = random()?;
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let state = random()?;
        let mut pairs = vec![
            ("client_id", oauth.client_id.as_str()),
            ("response_type", "code"),
            ("redirect_uri", redirect.as_str()),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("state", &state),
            ("resource", url),
        ];
        if !d.scopes.is_empty() {
            pairs.push(("scope", &d.scopes))
        }
        show(&format!("{}?{}", d.auth, form(&pairs)))?;
        let code=timeout(Duration::from_secs(180),async{
            let (mut socket,source)=callback_socket.accept().await.map_err(|_|Error::Unavailable)?;
            if !source.ip().is_loopback(){return Err(Error::Denied)}
            let mut header=Zeroizing::new(vec![]);
            loop{
                header.push(socket.read_u8().await.map_err(|_|Error::Protocol)?);
                if header.len()>16384{return Err(Error::TooLarge)}
                if header.ends_with(b"\r\n\r\n"){break}
            }
            let code=callback(std::str::from_utf8(&header).map_err(|_|Error::Protocol)?,&addr,&state,&oauth.issuer,d.require_iss);
            let status=if code.is_ok(){"200 OK"}else{"400 Rejected"};
            let _=socket.write_all(format!("HTTP/1.1 {status}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\nContent-Length: 0\r\n\r\n").as_bytes()).await;
            code
        }).await.map_err(|_|Error::Timeout)??;
        let body = form(&[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("client_id", &oauth.client_id),
            ("redirect_uri", &redirect),
            ("code_verifier", &verifier),
            ("resource", url),
        ]);
        let response = timeout(wait, exchange(&d.token, *private_network, Some(body)))
            .await
            .map_err(|_| Error::Timeout)??;
        if response.status != 200 {
            return Err(Error::Authentication);
        }
        let mut response = parse(&response.data)?;
        if !response["token_type"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case("bearer"))
        {
            return Err(Error::Authentication);
        }
        if let Some(scopes) = response.get("scope") {
            let actual = scopes
                .as_str()
                .ok_or(Error::Protocol)?
                .split_ascii_whitespace()
                .collect::<BTreeSet<_>>();
            if actual != d.scopes.split_ascii_whitespace().collect() {
                return Err(Error::Denied);
            }
        }
        let validity = response
            .get("expires_in")
            .map(|v| v.as_u64().ok_or(Error::Protocol))
            .transpose()?
            .unwrap_or(3600)
            .min(86400);
        let Value::String(value) = response["access_token"].take() else {
            return Err(Error::Authentication);
        };
        let value = Zeroizing::new(value);
        if value.is_empty()
            || value.len() > 8192
            || !value.bytes().all(|b| (33..=126).contains(&b))
            || validity < 2
        {
            return Err(Error::Authentication);
        }
        Ok(Credential {
            stamp: self.stamp.clone(),
            value,
            expires: Some(Instant::now() + Duration::from_secs(validity - 1)),
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_issuer_and_callback() {
        let check = |q: &str| {
            callback(
                &format!("GET /callback?{q} HTTP/1.1\r\nHost: 127.0.0.1:1234\r\n\r\n"),
                "127.0.0.1:1234",
                "nonce",
                "https://issuer",
                true,
            )
        };
        assert_eq!(
            check("state=nonce&code=c&iss=https%3A%2F%2Fissuer")
                .unwrap()
                .as_str(),
            "c"
        );
        for query in [
            "code=c&state=nonce",
            "code=c&state=nonce&iss=https://ISSUER",
            "code=c&state=x&iss=https://issuer",
            "code=c&state=nonce&state=nonce&iss=https://issuer",
            "code=c&iss=https://issuer&state=nonce&error=refused",
        ] {
            assert!(check(query).is_err())
        }
        assert!(params("Bearer scope=\"read\",scope=\"more\"").is_err());
    }
}
