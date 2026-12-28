//! A registered handle identifies one resource on this host. Arguments
//! cannot select a different URI, device, handler, revision or account.
use super::*;
use antigem_engine::{Call, Permit, Review, Tools};
use serde_json::{Value, json};

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Operation {
    Read,
    AtomicReplace,
    Invoke,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct Grant {
    pub name: String,
    pub handle: RequestId,
    pub description: String,
    pub revision: u64,
    pub expires_ms: u64,
    pub operation: Operation,
}
impl Grant {
    pub(super) fn schema(&self) -> Value {
        let params = match self.operation {
            Operation::Read => json!({"properties":{},"required":[]}),
            Operation::AtomicReplace => {
                json!({"properties":{"revision":{"type":"integer","enum":[self.revision]},"text":{"type":"string","maxLength":32768}},"required":["revision","text"]})
            }
            Operation::Invoke => {
                json!({"properties":{"input":{"type":"string","maxLength":32768}},"required":["input"]})
            }
        };
        json!({"name":self.name,"description":self.description,"parameters":{"type":"object","properties":params["properties"],"required":params["required"],"additionalProperties":false}})
    }
    fn accepts(&self, call: &Call, now: Clock) -> bool {
        let Some(args) = call.arguments.as_object() else {
            return false;
        };
        if self.name != call.name || now.unix_ms >= self.expires_ms {
            return false;
        }
        let text = |k: &str| call.arguments[k].as_str().is_some_and(|s| s.len() <= 32768);
        match self.operation {
            Operation::Read => args.is_empty(),
            Operation::AtomicReplace => {
                args.len() == 2 && call.arguments["revision"] == self.revision && text("text")
            }
            Operation::Invoke => args.len() == 1 && text("input"),
        }
    }
}
pub(super) fn validate(
    grants: Vec<Grant>,
    caps: &HostCapabilities,
    p: &Profile,
    privacy: &Privacy,
) -> Result<BTreeMap<String, Grant>> {
    if grants.len() > 32
        || (!grants.is_empty() && (p.preset == Preset::Blank || !p.route.dialect.caps().tools))
    {
        return Err(Error::Unsupported);
    }
    let mut map = BTreeMap::new();
    for g in grants {
        let supported = match g.operation {
            Operation::Read => caps.available.contains(&Capability::Read),
            Operation::AtomicReplace => {
                p.preset == Preset::Coding && caps.available.contains(&Capability::AtomicEdit)
            }
            Operation::Invoke => p.preset == Preset::Coding,
        };
        privacy.require_clean(&g.description)?;
        privacy.require_clean(&g.name)?;
        privacy.require_clean(g.handle.as_str())?;
        if !supported
            || g.revision == 0
            || g.description.is_empty()
            || g.description.len() > 1024
            || !g.name.starts_with("host_")
            || g.name.len() > 64
            || !g
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Err(Error::Denied);
        }
        if map.insert(g.name.clone(), g).is_some() {
            return Err(Error::RequestConflict);
        }
    }
    Ok(map)
}

struct Check<'a>(&'a BTreeMap<String, Grant>, Clock, &'a Privacy);
impl Tools for Check<'_> {
    fn review(&mut self, call: &Call) -> Review {
        let Some(g) = self.0.get(&call.name).filter(|g| g.accepts(call, self.1)) else {
            return Review::Deny;
        };
        if self.2.validate_json(&call.arguments).is_err() {
            return Review::Deny;
        }
        Review::Confirm(json!({"grant":g,"arguments":call.arguments}).to_string())
    }
}
#[derive(Serialize)]
pub struct HostCall {
    pub ticket: RequestId,
    pub binding: Binding,
    pub effect: EffectId,
    pub grant: Grant,
    pub call: Call,
}
pub(super) struct Effect {
    permit: Permit,
    ticket: RequestId,
    grant: Grant,
}

impl Backend {
    pub fn review_tool(&mut self, now: Clock) -> Result<()> {
        self.engine
            .review(&mut Check(&self.grants, now, &self.privacy), now)
    }
    pub fn begin_tool(&mut self, now: Clock) -> Result<HostCall> {
        self.summary()?;
        if self.effect.is_some() {
            return Err(Error::Busy);
        }
        let ticket = RequestId::new(random_id("host")?)?;
        let permit = self.engine.begin(now)?;
        let call = permit.call().clone();
        let Some(grant) = self
            .grants
            .get(&call.name)
            .filter(|g| g.accepts(&call, now) && permit.approved(now))
            .cloned()
        else {
            self.engine
                .finish(permit, Status::Blocked, "revoked".into(), None, now)?;
            return Err(Error::Denied);
        };
        let action = HostCall {
            ticket: ticket.clone(),
            binding: self.binding().clone(),
            effect: permit.effect().clone(),
            grant: grant.clone(),
            call,
        };
        self.effect = Some(Effect {
            permit,
            ticket,
            grant,
        });
        Ok(action)
    }
    pub fn reply_host_call(
        &mut self,
        ticket: &RequestId,
        status: Status,
        text: &str,
        now: Clock,
    ) -> Result<()> {
        self.summary()?;
        let effect = self
            .effect
            .as_ref()
            .filter(|e| e.ticket == *ticket)
            .ok_or(Error::StaleReply)?;
        let valid = self.grants.get(&effect.grant.name) == Some(&effect.grant)
            && now.unix_ms < effect.grant.expires_ms
            && text.len() <= 32768
            && self.privacy.require_clean(text).is_ok();
        let (status, result) = if valid {
            (status, text.to_owned())
        } else {
            (
                if effect.grant.operation == Operation::Read {
                    Status::Blocked
                } else {
                    Status::Uncertain
                },
                "result withheld".into(),
            )
        };
        let effect = self.effect.take().ok_or(Error::StaleReply)?;
        self.engine.finish(effect.permit, status, result, None, now)
    }
    pub fn revoke(&mut self, handle: &RequestId, now: Clock) -> Result<()> {
        self.summary()?;
        self.grants.retain(|_, g| &g.handle != handle);
        self.pending = None;
        if self
            .effect
            .as_ref()
            .is_some_and(|e| &e.grant.handle == handle)
        {
            self.engine.fail(Error::DeliveryUnknown, now)?;
            self.effect = None;
        }
        if self.active.is_some() {
            self.abort_transport(Error::Denied, now)?
        }
        Ok(())
    }
}
