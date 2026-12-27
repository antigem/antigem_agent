//! Explicit, single-repository resolution. Only the trusted host creates the
//! transport. An archive redirect can carry a short-lived signed query, so
//! redirect locations stay out of reports, errors and durable provenance.
use super::*;
use crate::{
    archive::Stage,
    source::{Origin, Source, immutable, valid_ref},
};
use antigem_providers::editor::escape;
use antigem_store::Database;
use std::{fs::File, future::Future, pin::Pin};
use zeroize::Zeroizing;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Commit,
    Archive,
    Download,
}
pub struct Request<'a> {
    pub url: &'a str,
    pub purpose: Purpose,
    pub limit: u64,
    credential: Option<&'a str>,
}
impl Request<'_> {
    pub fn credential(&self) -> Option<&str> {
        self.credential
    }
}
pub struct Reply {
    pub status: u16,
    pub location: Option<Zeroizing<String>>,
}
pub trait Fetch {
    fn get<'a>(
        &'a self,
        request: Request<'a>,
        out: &'a mut File,
    ) -> Pin<Box<dyn Future<Output = Result<Reply>> + 'a>>;
}
#[derive(Serialize)]
pub struct Preview {
    source: Source,
    pub identity: Option<RequestId>,
    pub hosts: [String; 2],
    pub max_bytes: u64,
    pub approval: String,
}
impl Preview {
    pub fn new(source: Source, identity: Option<RequestId>) -> Result<Self> {
        source.validate()?;
        if !matches!(source.origin, Origin::GitHub { .. }) || source.target != source::Target::Agent
        {
            return Err(Error::Denied);
        }
        let approval = hash(encode(&(&source, &identity))?);
        Ok(Self {
            source,
            identity,
            hosts: ["api.github.com".into(), "codeload.github.com".into()],
            max_bytes: MAX_FETCH,
            approval,
        })
    }
    pub fn authorize(self, approved: &str, token: Option<String>) -> Result<Download> {
        let secret = token.map(Zeroizing::new);
        if self.approval != approved
            || self.approval != hash(encode(&(&self.source, &self.identity))?)
            || self.identity.is_some() != secret.is_some()
        {
            return Err(Error::Denied);
        }
        if secret.as_ref().is_some_and(|s| {
            s.is_empty() || s.len() > 8192 || !s.bytes().all(|c| (33..=126).contains(&c))
        }) {
            return Err(Error::Authentication);
        }
        Ok(Download {
            source: self.source,
            secret,
        })
    }
}
pub struct Download {
    source: Source,
    secret: Option<Zeroizing<String>>,
}
impl Download {
    async fn commit(
        &self,
        db: &Database,
        peer: &impl Fetch,
        base: &str,
        rev: &str,
    ) -> Result<Option<String>> {
        if !valid_ref(rev) {
            return Err(Error::Denied);
        }
        let mut out = db.private_scratch(512)?;
        let url = format!("{base}/commits/{}", escape(rev));
        let result = peer
            .get(
                Request {
                    url: &url,
                    purpose: Purpose::Commit,
                    limit: 512,
                    credential: self.secret.as_ref().map(|t| t.as_str()),
                },
                &mut out,
            )
            .await?;
        match result.status {
            404 | 422 => return Ok(None),
            401 | 403 => return Err(Error::Authentication),
            200 => {}
            429 => return Err(Error::RateLimited),
            _ => return Err(Error::Unavailable),
        }
        out.rewind().map_err(|_| Error::Storage)?;
        let mut body = String::new();
        out.take(513)
            .read_to_string(&mut body)
            .map_err(|_| Error::Protocol)?;
        let sha = body.trim().to_owned();
        if !immutable(&sha) {
            return Err(Error::Protocol);
        }
        Ok(Some(sha.to_ascii_lowercase()))
    }
    pub async fn stage(self, db: &Database, transport: &impl Fetch) -> Result<Stage> {
        let Origin::GitHub {
            owner,
            repo,
            reference,
            subpath,
            tree_hint,
        } = &self.source.origin
        else {
            return Err(Error::Denied);
        };
        let _lease = db.budget().reserve(Kind::Stream, None, 512 << 10)?;
        let base = format!("https://api.github.com/repos/{owner}/{repo}");
        let pinned = if immutable(reference) {
            reference.to_ascii_lowercase()
        } else {
            let exact = self.commit(db, transport, &base, reference).await?;
            if *tree_hint {
                let mut hint = reference.clone();
                for (i, part) in subpath.split('/').enumerate() {
                    if i >= 6 {
                        return Err(Error::RequestConflict);
                    }
                    hint.push('/');
                    hint.push_str(part);
                    if valid_ref(&hint) && self.commit(db, transport, &base, &hint).await?.is_some()
                    {
                        return Err(Error::RequestConflict);
                    }
                }
            }
            exact.ok_or(Error::Unavailable)?
        };
        let url = format!("{base}/tarball/{pinned}");
        let mut file = db.private_scratch(MAX_FETCH)?;
        let mut result = transport
            .get(
                Request {
                    url: &url,
                    purpose: Purpose::Archive,
                    limit: MAX_FETCH,
                    credential: self.secret.as_ref().map(|t| t.as_str()),
                },
                &mut file,
            )
            .await?;
        if result.status == 302 {
            let target = result.location.take().ok_or(Error::Protocol)?;
            let uri = antigem_providers::plan::wire_destination(&target)?;
            let prefix = format!("/{owner}/{repo}/");
            if uri.scheme_str() != Some("https")
                || uri.authority().map(|v| v.as_str()) != Some("codeload.github.com")
                || !["legacy.tar.gz", "tar.gz"].iter().any(|kind| {
                    uri.path()
                        .eq_ignore_ascii_case(&format!("{prefix}{kind}/{pinned}"))
                })
            {
                return Err(Error::Denied);
            }
            file.set_len(0).map_err(|_| Error::Storage)?;
            file.rewind().map_err(|_| Error::Storage)?;
            result = transport
                .get(
                    Request {
                        url: &target,
                        purpose: Purpose::Download,
                        limit: MAX_FETCH,
                        credential: None,
                    },
                    &mut file,
                )
                .await?;
        }
        match result.status {
            200 => Stage::compressed(db, self.source, &mut file, Some(pinned), true),
            401 | 403 => Err(Error::Authentication),
            429 => Err(Error::RateLimited),
            _ => Err(Error::Unavailable),
        }
    }
}
#[cfg(feature = "network")]
pub struct GitHub;
#[cfg(feature = "network")]
impl Fetch for GitHub {
    fn get<'a>(
        &'a self,
        r: Request<'a>,
        out: &'a mut File,
    ) -> Pin<Box<dyn Future<Output = Result<Reply>> + 'a>> {
        use http_body_util::{BodyExt, Empty};
        use hyper::{body::Bytes, client::conn::http1};
        use hyper_util::rt::TokioIo;
        use std::time::Duration;
        struct Driver(tokio::task::JoinHandle<()>);
        impl Drop for Driver {
            fn drop(&mut self) {
                self.0.abort()
            }
        }
        Box::pin(async move {
            tokio::time::timeout(Duration::from_secs(30), async {
                let uri = antigem_providers::plan::wire_destination(r.url)?;
                let host = if r.purpose == Purpose::Download {
                    "codeload.github.com"
                } else {
                    "api.github.com"
                };
                if uri.scheme_str() != Some("https")
                    || uri.authority().map(|v| v.as_str()) != Some(host)
                {
                    return Err(Error::Denied);
                }
                let stream = antigem_native::http::dial(r.url, false).await?;
                let (mut client, conn) = http1::Builder::new()
                    .max_buf_size(65536)
                    .handshake(TokioIo::new(stream))
                    .await
                    .map_err(|_| Error::Protocol)?;
                let _driver = Driver(tokio::spawn(async move {
                    let _ = conn.await;
                }));
                let mut request =
                    http::Request::get(uri.path_and_query().ok_or(Error::InvalidMessage)?.as_str())
                        .header("host", host)
                        .header(
                            "user-agent",
                            concat!("AntiGem-Agent/", env!("CARGO_PKG_VERSION")),
                        )
                        .header("connection", "close");
                if r.purpose != Purpose::Download {
                    request = request.header(
                        "accept",
                        if r.purpose == Purpose::Commit {
                            "application/vnd.github.sha"
                        } else {
                            "application/vnd.github+json"
                        },
                    );
                    if let Some(token) = r.credential {
                        let mut header = http::HeaderValue::from_str(&format!("Bearer {token}"))
                            .map_err(|_| Error::Authentication)?;
                        header.set_sensitive(true);
                        request = request.header("authorization", header)
                    }
                }
                let reply = client
                    .send_request(
                        request
                            .body(Empty::<Bytes>::new())
                            .map_err(|_| Error::InvalidMessage)?,
                    )
                    .await
                    .map_err(|_| Error::Unavailable)?;
                let status = reply.status().as_u16();
                let location = reply
                    .headers()
                    .get("location")
                    .map(|v| {
                        v.to_str()
                            .map(|s| Zeroizing::new(s.to_owned()))
                            .map_err(|_| Error::Protocol)
                    })
                    .transpose()?;
                if status == 200 {
                    if reply.headers().contains_key("content-encoding") {
                        return Err(Error::Unsupported);
                    }
                    let mut left = r.limit;
                    let mut body = reply.into_body();
                    while let Some(frame) = body.frame().await {
                        let bytes = frame
                            .map_err(|_| Error::Interrupted)?
                            .into_data()
                            .map_err(|_| Error::Protocol)?;
                        left = left
                            .checked_sub(bytes.len() as u64)
                            .ok_or(Error::TooLarge)?;
                        out.write_all(&bytes).map_err(|_| Error::Storage)?;
                    }
                }
                Ok(Reply { status, location })
            })
            .await
            .map_err(|_| Error::Timeout)?
        })
    }
}
