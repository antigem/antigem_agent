use super::*;
use antigem_agents::{Choice, Id, Reason, tools};
use antigem_native::workspace::ServiceReview;
pub(super) struct Pending {
    pub review: ServiceReview,
    job: tools::Review,
}

impl Input {
    pub(super) async fn delegation(
        &mut self,
        ws: &mut Workspace,
        call: &Call,
        time: Clock,
    ) -> Result<Pending> {
        let mut review = ws.review_service_from(call, "agents", time)?;
        let effective = review.call();
        let op = tools::Operation::parse(&effective.name, &effective.arguments)?;
        let panel = self.agents.as_ref().ok_or(Error::Unavailable)?;
        let mut job = panel.model.prepare(op, time.unix_ms)?;
        if let Some(p) = job.assignment() {
            match p.resolution.reason {
                Reason::Ask => {
                    print_json(p)?;
                    let c = panel.c.clone();
                    let target=self.prompt("Select the target ID for this delegation only. Anything else denies it.",ws).await?;
                    job.pick(
                        &c,
                        Choice {
                            target: Some(Id::new(target)?),
                            override_pin: false,
                        },
                        crate::agents::now(),
                    )?;
                    if job
                        .assignment()
                        .is_none_or(|p| p.resolution.selected.is_none())
                    {
                        return Err(Error::Unavailable);
                    }
                }
                Reason::Unavailable => {
                    print_json(p)?;
                    return Err(Error::Unavailable);
                }
                _ => {}
            }
        }
        review.describe(job.preview()?)?;
        Ok(Pending { review, job })
    }
    pub(super) async fn execute_agent(
        &mut self,
        pending: Pending,
        ws: &mut Workspace,
        permit: &Permit,
        time: Clock,
    ) -> Result<String> {
        let call = ws.authorize_service(pending.review, permit, time)?;
        let c = self.agents.as_ref().ok_or(Error::Unavailable)?.c.clone();
        let execute = pending.job.execute(&c, None, time.unix_ms);
        tokio::pin!(execute);
        let result = loop {
            tokio::select! {
                biased;
                reply=&mut execute=>break reply?,
                line=self.rx.recv()=>{
                    let line=line.ok_or(Error::Cancelled)?;
                    if !self.control(&line,ws)?{eprintln!("Waiting for delegated work. Use /agent-status or /agent-cancel CHILD.")}
                }
            }
        };
        ws.filter_service("agents", &call, &result, true)
    }
}
