use super::*;
#[derive(Deserialize)]
struct Spawned {
    child: SessionId,
}
use agents::{Choice, Detail, Reason, Report};
fn status(detail: &Detail) -> Value {
    json!({"child":detail.receipt.child,"state":detail.state,"pendingEffect":detail.pending_effect,
        "queued":detail.queued_messages,"error":detail.error})
}
fn report(r: Report) -> Value {
    let f = r.findings;
    json!({"child":r.child,"outcome":r.outcome,"error":r.error,
        "summary":f.summary,"risks":f.risks,"untrusted":true,"usage":r.usage})
}
impl Access {
    pub(super) fn schemas(&self) -> Result<Value> {
        let grant = &self.server.grant;
        let mut offered = vec![];
        for (name, mut spec) in tools::schemas() {
            if !grant.methods.contains(&name) {
                continue;
            }
            let mut schema = spec["parameters"].take();
            if schema["properties"].get("role").is_some() {
                schema["properties"]["role"]["enum"] = json!(grant.roles)
            }
            offered
                .push(json!({"name":name,"description":spec["description"],"inputSchema":schema}))
        }
        Ok(json!({"tools":offered}))
    }
    fn live(&self) -> Result<u64> {
        if self.closed.get() {
            return Err(Error::Interrupted);
        }
        self.server.check()
    }
    async fn ask(
        &self,
        name: &str,
        review: &tools::Review,
        choices: Vec<RequestId>,
    ) -> Result<Decision> {
        let s = &self.server;
        self.live()?;
        let preview = review.preview()?;
        s.guard.require_clean(&preview)?;
        let pending = Review {
            principal: s.grant.principal.clone(),
            profile: s.grant.profile.clone(),
            method: name.to_owned(),
            preview,
            choices,
        };
        let decision = tokio::time::timeout(Duration::from_secs(60), s.consent.review(pending))
            .await
            .map_err(|_| Error::Expired)?;
        self.live()?;
        Ok(decision)
    }
    async fn execute(&self, name: &str, args: &Value) -> Result<Value> {
        let s = &self.server;
        let now = self.live()?;
        if !s.grant.methods.contains(name) {
            return Err(Error::Denied);
        }
        s.guard.validate_json(args)?;
        if !args.is_object() || args.to_string().contains("agm1-") {
            return Err(Error::Denied);
        }
        let op = Operation::parse(name, args)?;
        if let Operation::AgentSend { child, nonce, text } = &op {
            if let Some(prior) = s.caller.message_receipt(child, nonce, text, now)? {
                return Ok(json!({"queued":prior}));
            }
        }
        let mut review = s.caller.prepare(op, now)?;
        if let Some(p) = review.assignment() {
            if p.resolution.reason == Reason::Ask {
                let eligible = p
                    .resolution
                    .eligible
                    .iter()
                    .map(|i| i.target.clone())
                    .collect::<Vec<_>>();
                if eligible.is_empty() {
                    return Err(Error::Unavailable);
                }
                let Decision::Pick(target) = self.ask(name, &review, eligible.clone()).await?
                else {
                    return Err(Error::Denied);
                };
                if !eligible.contains(&target) {
                    return Err(Error::Denied);
                }
                review.pick(
                    &s.authority,
                    Choice {
                        target: Some(target),
                        override_pin: false,
                    },
                    self.live()?,
                )?;
            }
            if review
                .assignment()
                .is_none_or(|p| p.resolution.selected.is_none())
            {
                return Err(Error::Unavailable);
            }
        }
        // A committed receipt never authorizes a new effect.
        if (review.assignment().is_some() || name == "agent_send")
            && !matches!(self.ask(name, &review, vec![]).await?, Decision::Allow)
        {
            return Err(Error::Denied);
        }
        let text = review.execute(&s.authority, None, self.live()?).await?;
        self.live()?;
        let raw = text.as_bytes();
        let value = match name {
            "agents_list" => {
                let mut data: Value = decode(raw)?;
                if let Some(list) = data.as_array_mut() {
                    Value::Array(
                        list.iter()
                            .map(|r| json!({"id":r["id"],"name":r["name"],"purpose":r["purpose"]}))
                            .collect(),
                    )
                } else {
                    let role = &data["role"];
                    json!({"id":role["id"],"name":role["name"],"purpose":role["purpose"],
                        "available":data["candidates"].as_array().is_some_and(|v|!v.is_empty())})
                }
            }
            "agent_spawn" => json!({"child":decode::<Spawned>(raw)?.child}),
            "agent_cancel" => json!({"stopped":decode::<u16>(raw)?}),
            "agent_send" => json!({"queued":decode::<u16>(raw)?}),
            "agent_status" => status(&decode(raw)?),
            "agent_wait" => Value::Array(decode::<Vec<Detail>>(raw)?.iter().map(status).collect()),
            "agent_result" => report(decode(raw)?),
            _ => return Err(Error::Unsupported),
        };
        s.guard.validate_json(&value)?;
        bounded_json(&value, 49152)?;
        Ok(value)
    }
    pub(super) async fn call(&self, name: &str, args: &Value) -> Value {
        let (data, error) = match self.execute(name, args).await {
            Ok(v) => (v, false),
            Err(e) => {
                let reason = match e {
                    Error::Budget | Error::Busy => "capacity",
                    Error::Timeout => "timeout",
                    Error::RequestConflict | Error::RevisionConflict => "conflict",
                    Error::InvalidMessage | Error::InvalidId | Error::TooLarge => {
                        "invalid arguments"
                    }
                    Error::DeliveryUnknown => "review required",
                    _ => "unavailable or denied",
                };
                (json!({"error":reason}), true)
            }
        };
        json!({"isError":error,"content":[{"type":"text","text":data.to_string()}],"structuredContent":{"value":data}})
    }
}
