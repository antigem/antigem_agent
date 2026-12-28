//! Agent MCP. Only the authenticated host can create a session, select
//! a principal or answer consent requests. No peer-supplied identity.
use antigem_acp::rpc::{self, Fault, Handler, LocalTask, Peer, Stop};
use antigem_agents::{
    self as agents, Caller, Coordinator,
    tools::{self, Operation},
};
use antigem_contract::*;
use antigem_engine::budget::{Kind, Lease};
use antigem_providers::privacy::Privacy;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    time::Duration,
};
use subtle::ConstantTimeEq;
use tokio::time::Instant;
use zeroize::Zeroizing;
mod protocol;
mod tools_api;

pub const TICKET_LEN: usize = 69;
pub const AUDIENCE: &str = "antigem-agent-mcp-v1";
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub principal: ActorId,
    pub profile: ProfileId,
    pub host: HostId,
    pub workspace: WorkspaceId,
    pub parent: RunId,
    pub roles: BTreeSet<RequestId>,
    pub methods: BTreeSet<String>,
    pub max_children: u16,
    pub limit_micros: Option<u64>,
    pub expires_ms: u64,
    pub cancel_on_disconnect: bool,
}
#[derive(Serialize)]
pub struct Review {
    pub principal: ActorId,
    pub profile: ProfileId,
    pub method: String,
    pub preview: String,
    pub choices: Vec<RequestId>,
}
pub enum Decision {
    Allow,
    Deny,
    Pick(RequestId),
}
pub type DecisionFuture = LocalTask<Decision>;
pub trait Consent {
    fn review(&self, item: Review) -> LocalTask<Decision>;
}
pub struct Ticket(Zeroizing<String>);
impl Ticket {
    /// Transport bootstrap only. Never serialize into a protocol frame.
    pub fn expose(&self) -> &str {
        self.0.as_str()
    }
}
pub struct Server {
    authority: Coordinator,
    grant: Grant,
    caller: Caller,
    consent: Rc<dyn Consent>,
    guard: Privacy,
    verifier: [u8; 32],
    born: Instant,
    base: u64,
    revoked: Stop,
    live: Cell<bool>,
    _lease: Lease,
}
impl Server {
    pub fn issue(
        authority: Coordinator,
        grant: Grant,
        consent: Rc<dyn Consent>,
        mut guard: Privacy,
        now: u64,
    ) -> Result<(Rc<Self>, Ticket)> {
        let owner = authority.owner();
        if grant.host != owner.host
            || grant.workspace != owner.workspace
            || grant.parent != owner.root
            || grant.principal == owner.actor
            || grant.roles.is_empty()
            || grant.roles.len() > 64
            || grant.methods.is_empty()
            || grant
                .methods
                .iter()
                .any(|m| !tools::NAMES.contains(&m.as_str()))
            || grant.expires_ms <= now
            || grant.expires_ms - now > 86400000
        {
            return Err(Error::Denied);
        }
        guard.validate_json(&json!(grant))?;
        let cfg = authority.config();
        for key in &grant.roles {
            let r = cfg.roles.get(key).ok_or(Error::Denied)?;
            if !r.enabled()
                || r.invocation == agents::Invocation::Manual
                || !r.children.is_empty()
                || !r.servers.is_empty()
                || r.tools.iter().any(|s| tools::NAMES.contains(&s.as_str()))
                || r.targets
                    .iter()
                    .any(|id| cfg.targets[id].backend.profile_id() == &grant.profile)
            {
                return Err(Error::Denied);
            }
        }
        let scope = encode(&(
            AUDIENCE,
            &grant.principal,
            &grant.profile,
            &grant.parent,
            &grant.workspace,
            &grant.host,
        ))?;
        let subject = ActorId::new(format!("mcp-{:x}", Sha256::digest(scope)))?;
        let caller = authority
            .client(subject, grant.roles.clone(), grant.expires_ms, false)?
            .constrained(grant.max_children, grant.limit_micros)?;
        let mut token = Zeroizing::new([0u8; 32]);
        getrandom::fill(&mut *token).map_err(|_| Error::Unavailable)?;
        let mut value = Zeroizing::new(String::from("agm1-"));
        for byte in token.iter() {
            use std::fmt::Write;
            write!(&mut *value, "{byte:02x}").map_err(|_| Error::Storage)?;
        }
        guard.register(value.to_string())?;
        let verifier = Sha256::digest(value.as_bytes()).into();
        let lease = authority
            .database()
            .budget()
            .reserve(Kind::Cache, None, 65536)?;
        Ok((
            Rc::new(Self {
                authority,
                grant,
                caller,
                consent,
                guard,
                verifier,
                born: Instant::now(),
                base: now,
                revoked: Stop::default(),
                live: Cell::new(false),
                _lease: lease,
            }),
            Ticket(value),
        ))
    }
    pub fn grant(&self) -> &Grant {
        &self.grant
    }
    fn now(&self) -> u64 {
        self.base
            .saturating_add(self.born.elapsed().as_millis() as u64)
    }
    fn check(&self) -> Result<u64> {
        if self.revoked.cancelled() {
            return Err(Error::Denied);
        }
        let now = self.now();
        if now >= self.grant.expires_ms {
            return Err(Error::Expired);
        }
        Ok(now)
    }
    pub fn revoke(&self) {
        self.revoked.cancel()
    }
    pub fn authenticate(self: &Rc<Self>, audience: &str, credential: &[u8]) -> Result<Access> {
        self.check()?;
        if audience != AUDIENCE
            || credential.len() != TICKET_LEN
            || !bool::from(self.verifier.ct_eq(&Sha256::digest(credential)))
        {
            return Err(Error::Authentication);
        }
        if self.live.replace(true) {
            return Err(Error::Busy);
        }
        Ok(Access {
            server: self.clone(),
            closed: Cell::new(false),
        })
    }
}
/// One live connection per issued credential. A lost transport may
/// reconnect until expiry. It keeps the same coordinator idempotency scope.
pub struct Access {
    server: Rc<Server>,
    closed: Cell<bool>,
}
impl Access {
    fn close(&self) {
        if self.closed.replace(true) {
            return;
        }
        let s = &self.server;
        s.live.set(false);
        if s.grant.cancel_on_disconnect {
            let now = s.now();
            if let Ok(statuses) = s.authority.statuses() {
                for d in statuses.into_iter().filter(|d| !d.state.terminal()) {
                    let id = &d.receipt.child;
                    if s.caller.status(id, now).is_ok() {
                        if let Ok(nonce) =
                            antigem_store::random_id("disconnect").and_then(RequestId::new)
                        {
                            let _ = s.caller.cancel(id, &nonce, now);
                        }
                    }
                }
            }
        }
    }
}
impl Drop for Access {
    fn drop(&mut self) {
        self.close()
    }
}
