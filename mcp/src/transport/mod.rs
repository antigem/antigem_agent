//! Separate client credentials and an explicit owner decision per connection.
//! No connection pool crosses a principal, server, working directory or origin.
use super::*;
use crate::protocol::{Era, Listener, Packet, Peer, Pending, Reply, Session, Signal};
use std::sync::Mutex;
use zeroize::Zeroizing;
pub mod oauth;
#[cfg(target_os = "linux")]
mod stdio;
mod web;

pub type Recheck = Arc<dyn Fn() -> Result<()> + Send + Sync>;
pub struct Review {
    guard: Option<Recheck>,
    server: Arc<Server>,
    session: Session,
    stamp: String,
    preview: String,
}
fn key(server: &Server, session: &Session) -> Result<String> {
    Ok(digest(encode(&(
        digest(encode(server)?),
        &session.actor,
        &session.binding,
        session.auth_generation,
    ))?))
}
impl Review {
    pub fn new(server: Arc<Server>, session: Session, privacy: &Privacy) -> Result<Self> {
        server.validate(privacy)?;
        if server.connect == Connect::Disabled
            || session.auth_generation == 0
            || matches!(server.endpoint, Endpoint::Host { .. })
        {
            return Err(Error::Denied);
        }
        let stamp = key(&server, &session)?;
        let preview=String::from_utf8(encode(&json!({"actor":session.actor,"binding":session.binding,"auth_generation":session.auth_generation,
            "server":&*server,"access":if server.endpoint.is_http(){"Connect only to the selected URL. Discovery and notifications disclose this client and the configured credential."}
                else{"Start this exact trusted process with account-level file and network access. Only listed environment variables and a separately selected credential are supplied."}
        }))?).map_err(|_|Error::Protocol)?;
        Ok(Self {
            guard: None,
            server,
            session,
            stamp,
            preview,
        })
    }
    pub fn guarded(mut self, guard: Recheck) -> Result<Self> {
        guard()?;
        self.guard = Some(guard);
        Ok(self)
    }
    pub fn preview(&self) -> &str {
        &self.preview
    }
    pub fn stamp(&self) -> &str {
        &self.stamp
    }
    pub fn bind(&self, secret: String) -> Result<Credential> {
        if matches!(self.server.endpoint, Endpoint::Http { oauth: Some(_), .. }) {
            return Err(Error::Authentication);
        }
        let value = Zeroizing::new(secret);
        if !self.server.endpoint.requires_secret()
            || value.is_empty()
            || value.len() > 8192
            || value.chars().any(char::is_control)
            || self.server.endpoint.is_http() && !value.bytes().all(|b| (33..=126).contains(&b))
        {
            return Err(Error::Authentication);
        }
        Ok(Credential {
            stamp: self.stamp.clone(),
            value,
            expires: None,
        })
    }
    pub fn approve(
        self,
        session: &Session,
        stamp: &str,
        credential: Option<Credential>,
        budget: &Budget,
    ) -> Result<Arc<dyn Peer>> {
        self.session.check(session)?;
        if let Some(check) = &self.guard {
            check()?
        }
        if self.stamp != stamp {
            return Err(Error::Denied);
        }
        if self.server.endpoint.requires_secret() != credential.is_some()
            || credential.as_ref().is_some_and(|c| c.stamp != self.stamp)
        {
            return Err(Error::Authentication);
        }
        let _lease = budget.reserve(
            Kind::Stream,
            Some(&session.binding.session_id),
            self.server.limits.response_bytes as u64 * 3 + 65536,
        )?;
        let authority = Authority {
            guard: self.guard,
            stamp: self.stamp,
            credential,
            _lease,
            signal: Mutex::new(None),
        };
        match &self.server.endpoint {
            Endpoint::Http {
                url,
                private_network,
                ..
            } => Ok(Arc::new(web::Http::new(
                url.clone(),
                *private_network,
                authority,
            ))),
            #[cfg(target_os = "linux")]
            Endpoint::Stdio { .. } => {
                Ok(Arc::new(stdio::StdioPeer::open(&self.server, authority)?))
            }
            _ => Err(Error::Unsupported),
        }
    }
}
pub struct Credential {
    stamp: String,
    value: Zeroizing<String>,
    expires: Option<tokio::time::Instant>,
}
struct Authority {
    guard: Option<Recheck>,
    stamp: String,
    credential: Option<Credential>,
    _lease: Lease,
    signal: Mutex<Option<Signal>>,
}
impl Authority {
    fn recheck(&self) -> Result<()> {
        if let Some(guard) = &self.guard {
            if let Err(e) = guard() {
                self.close();
                return Err(e);
            }
        }
        Ok(())
    }
    fn verify(&self, server: &Server, session: &Session, privacy: &mut Privacy) -> Result<()> {
        self.recheck()?;
        if self.stamp != key(server, session)?
            || self
                .signal
                .lock()
                .map_err(|_| Error::Unavailable)?
                .is_some()
        {
            return Err(Error::WrongBinding);
        }
        if let Some(c) = &self.credential {
            privacy.register(c.value.to_string())?
        }
        Ok(())
    }
    fn attach(&self, signal: Signal) {
        let mut holder = self.signal.lock().unwrap_or_else(|e| e.into_inner());
        if holder.is_some() {
            signal.close()
        } else {
            *holder = Some(signal)
        }
    }
    fn close(&self) {
        if let Some(s) = self
            .signal
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            s.close()
        }
    }
}
