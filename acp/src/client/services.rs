//! Picker-only client services. A peer cannot widen a profile's file list
//! or turn an elicitation answer into a persistent permission.
use super::callbacks::Callbacks;
use super::*;
use crate::rpc::{Answer, Fault};
use std::path::Path;
fn number(p: &Value, key: &str, default: u32) -> Answer<u32> {
    if p[key].is_null() {
        return Ok(default);
    }
    p[key]
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n > 0)
        .ok_or(Fault::PARAMS)
}
impl Callbacks {
    pub(super) fn active(&self, p: &Value) -> Answer<Stop> {
        let capture = self.capture.borrow();
        let active = capture
            .as_ref()
            .filter(|c| {
                !c.replay
                    && !c.cancel
                    && !c.stop.cancelled()
                    && !c.callbacks_closed.cancelled()
                    && p["sessionId"] == c.id
            })
            .ok_or(Fault::DENIED)?;
        Ok(active.callbacks_closed.clone())
    }
    pub(super) async fn read(&self, p: &Value) -> Answer {
        let path = Path::new(field(p, "path", 4096)?);
        let relative = path
            .strip_prefix(&self.cwd)
            .ok()
            .and_then(Path::to_str)
            .filter(|v| self.files.contains(*v))
            .ok_or(Fault::DENIED)?;
        let start = number(p, "line", 1)?;
        let count = number(p, "limit", u32::MAX)?;
        let _lease = Budget::process().reserve(Kind::Tool, None, 3 << 20)?;
        let root = self.cwd.clone();
        let scope = self.workspace.clone();
        let guard = self.privacy.clone();
        let name = relative.to_owned();
        let source = tokio::task::spawn_blocking(move || {
            antigem_native::workspace::Workspace::editor_text(
                Path::new(&root),
                &scope,
                &name,
                guard,
            )
        })
        .await
        .map_err(|_| Fault::INTERNAL)??;
        let mut content = String::new();
        for line in source
            .split_inclusive('\n')
            .skip((start - 1) as usize)
            .take(count as usize)
        {
            if content.len() + line.len() > 16384 {
                return Err(Fault::LIMIT);
            }
            content.push_str(line)
        }
        let question = Permission {
            profile: self.identity.clone(),
            workspace: self.workspace.clone(),
            session: field(p, "sessionId", 512)?.into(),
            source: "client_read",
            call: json!({"path":path,"line":start,"content":content}),
            options: vec![
                PermissionOption {
                    id: "allow".into(),
                    name: "Send this excerpt".into(),
                    kind: "allow_once".into(),
                },
                PermissionOption {
                    id: "reject".into(),
                    name: "Withhold".into(),
                    kind: "reject_once".into(),
                },
            ],
        };
        if self.interaction.choose(question).await.as_deref() != Some("allow") {
            return Err(Fault::DENIED);
        }
        self.active(p)?;
        if antigem_native::workspace::Workspace::identity(Path::new(&self.cwd))? != self.workspace {
            return Err(Fault::CONFLICT);
        }
        Ok(json!({"content":content}))
    }
    pub(super) async fn elicit(&self, p: &Value) -> Answer {
        bounded_json(p, 16384)?;
        self.privacy.validate_json(p)?;
        let schema = &p["requestedSchema"];
        let answer = &schema["properties"]["answer"];
        if p["mode"] != "form"
            || schema["type"] != "object"
            || schema["properties"]
                .as_object()
                .is_none_or(|m| m.len() != 1)
            || answer["type"] != "string"
            || answer.get("format").is_some()
            || answer.get("enum").is_some()
            || schema["required"] != json!(["answer"])
        {
            return Ok(json!({"action":"decline"}));
        }
        let prompt = field(p, "message", 4096)?;
        let input=self.interaction.form(json!({"session":p["sessionId"],"profile":self.identity,"question":prompt,"field":answer})).await;
        let Some(text) = input else {
            return Ok(json!({"action":"cancel"}));
        };
        self.privacy.require_clean(&text)?;
        if text.len() > 4096
            || text.chars().count() > number(answer, "maxLength", 4096)? as usize
            || text.chars().count() < (answer["minLength"].as_u64().unwrap_or_default() as usize)
        {
            return Err(Fault::PARAMS);
        }
        self.active(p)?;
        Ok(json!({"action":"accept","content":{"answer":text}}))
    }
}
