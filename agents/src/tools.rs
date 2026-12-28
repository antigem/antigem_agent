//! Small model-facing subset. Selection, grants, identity, ancestry and
//! approval answers are absent from the accepted command shapes.
use super::*;
use serde_json::{Value, json};
pub const NAMES: [&str; 7] = [
    "agents_list",
    "agent_spawn",
    "agent_send",
    "agent_status",
    "agent_wait",
    "agent_result",
    "agent_cancel",
];

pub fn schemas() -> BTreeMap<String, Value> {
    let mut schemas = BTreeMap::new();
    let mut add = |name: &str, description: &str, props: Value, required: &[&str]| {
        schemas.insert(
            name.to_owned(),
            json!({"name":name,"description":description,"parameters":{
            "type":"object","additionalProperties":false,"properties":props,"required":required}}),
        );
    };
    let id = json!({"type":"string","minLength":1,"maxLength":128});
    add(
        "agents_list",
        "List authorized roles or describe the available targets for one role.",
        json!({"role":id}),
        &[],
    );
    add(
        "agent_spawn",
        "Delegate one bounded assignment. The owner controls model selection and permissions.",
        json!({"role":id,"text":{"type":"string","maxLength":65536},"preferred":id,"nonce":id}),
        &["role", "text", "nonce"],
    );
    add(
        "agent_send",
        "Queue a message for the next child request boundary.",
        json!({"child":id,"nonce":id,"text":{"type":"string","maxLength":8192}}),
        &["child", "text", "nonce"],
    );
    add(
        "agent_status",
        "Get the current status of an owned child.",
        json!({"child":id}),
        &["child"],
    );
    add(
        "agent_wait",
        "Wait for any or all children without polling. Timeout leaves work active.",
        json!({"children":{"type":"array","minItems":1,"maxItems":32,"items":id},"mode":{"type":"string","enum":["any","all"]},
        "timeout_ms":{"type":"integer","maximum":600000,"minimum":1}}),
        &["children", "mode", "timeout_ms"],
    );
    add(
        "agent_result",
        "Read a bounded, untrusted child report. Reports cannot approve actions.",
        json!({"child":id}),
        &["child"],
    );
    add(
        "agent_cancel",
        "Cancel the specified branch.",
        json!({"child":id,"nonce":id}),
        &["child", "nonce"],
    );
    schemas
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(
    tag = "name",
    content = "arguments",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Operation {
    AgentsList {
        role: Option<Id>,
    },
    AgentSpawn {
        role: Id,
        text: String,
        preferred: Option<Id>,
        nonce: Id,
    },
    AgentSend {
        child: SessionId,
        nonce: Id,
        text: String,
    },
    AgentStatus {
        child: SessionId,
    },
    AgentWait {
        children: Vec<SessionId>,
        mode: WaitFor,
        timeout_ms: u64,
    },
    AgentResult {
        child: SessionId,
    },
    AgentCancel {
        child: SessionId,
        nonce: Id,
    },
}
impl Operation {
    pub fn parse(name: &str, args: &Value) -> Result<Self> {
        if !NAMES.contains(&name) {
            return Err(Error::Unsupported);
        }
        let op: Self = decode(&encode(&json!({"name":name,"arguments":args}))?)?;
        if let Self::AgentWait {
            children,
            timeout_ms,
            ..
        } = &op
        {
            if children.is_empty() || children.len() > 32 || !(1..=600000).contains(timeout_ms) {
                return Err(Error::InvalidMessage);
            }
        }
        Ok(op)
    }
}
pub struct Review {
    c: Caller,
    op: Operation,
    preview: Option<Preview>,
    replay: Option<coordinator::Receipt>,
}
impl Caller {
    pub fn prepare(&self, op: Operation, now: u64) -> Result<Review> {
        let mut preview = None;
        let mut replay = None;
        match &op {
            Operation::AgentSpawn {
                role,
                text,
                preferred,
                nonce,
            } => {
                let task = Assignment {
                    role: role.clone(),
                    text: text.clone(),
                    nonce: nonce.clone(),
                    preferred: preferred.clone(),
                    context: Context::default(),
                };
                replay = self.lookup(&task, now)?;
                if replay.is_none() {
                    preview = Some(self.proposal(task, now)?)
                }
            }
            Operation::AgentsList { role } => {
                if let Some(id) = role {
                    self.describe(id, now)?;
                } else {
                    self.list(now)?;
                }
            }
            Operation::AgentWait { children, .. } => {
                for id in children {
                    self.status(id, now)?;
                }
            }
            Operation::AgentStatus { child }
            | Operation::AgentCancel { child, .. }
            | Operation::AgentResult { child }
            | Operation::AgentSend { child, .. } => {
                self.status(child, now)?;
            }
        }
        Ok(Review {
            c: self.clone(),
            op,
            preview,
            replay,
        })
    }
}
impl Review {
    pub fn assignment(&self) -> Option<&Preview> {
        self.preview.as_ref()
    }
    pub fn pick(&mut self, authority: &Coordinator, choice: Choice, now: u64) -> Result<()> {
        let task = self.assignment().ok_or(Error::StaleReply)?.task.clone();
        self.preview = Some(authority.preview(&self.c, task, Intent::Picked(choice), now)?);
        Ok(())
    }
    pub fn preview(&self) -> Result<String> {
        let raw = if let Some(preview) = &self.preview {
            bounded_json(preview, 120000)?
        } else {
            bounded_json(&self.op, 120000)?
        };
        String::from_utf8(raw).map_err(|_| Error::InvalidMessage)
    }
    pub fn waits(&self) -> bool {
        matches!(self.op, Operation::AgentWait { .. })
    }
    /// Host entry point after verifying an independent one-shot permit.
    /// The reviewer is consumed. No provider can call this via tool input.
    pub async fn execute(
        self,
        coordinator: &Coordinator,
        run: Option<&mut Run>,
        now: u64,
    ) -> Result<String> {
        if self.c.root() != &coordinator.owner().root {
            return Err(Error::WrongBinding);
        }
        let bytes = match self.op {
            Operation::AgentsList { role: None } => encode(&self.c.list(now)?)?,
            Operation::AgentsList { role: Some(id) } => encode(&self.c.describe(&id, now)?)?,
            Operation::AgentSpawn { .. } => {
                let receipt = if let Some(prior) = self.replay {
                    prior
                } else {
                    let p = self.preview.ok_or(Error::StaleReply)?;
                    coordinator.admit(&self.c, &p, Some(&p.approval), now)?
                };
                encode(&receipt)?
            }
            Operation::AgentSend { child, nonce, text } => {
                encode(&self.c.send(&child, &nonce, &text, now)?)?
            }
            Operation::AgentStatus { child } => encode(&self.c.status(&child, now)?)?,
            Operation::AgentResult { child } => encode(&self.c.result(&child, now)?)?,
            Operation::AgentWait {
                children,
                mode,
                timeout_ms,
            } => {
                let done = if let Some(run) = run {
                    run.wait_children(&children, mode, timeout_ms).await?
                } else {
                    self.c.wait(&children, mode, timeout_ms, now).await?
                };
                encode(&done)?
            }
            Operation::AgentCancel { child, nonce } => {
                encode(&self.c.cancel(&child, &nonce, now)?)?
            }
        };
        if bytes.len() > 65536 {
            return Err(Error::TooLarge);
        }
        String::from_utf8(bytes).map_err(|_| Error::InvalidMessage)
    }
}
