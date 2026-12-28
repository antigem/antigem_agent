use super::*;

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub enum Consumer {
    Teams,
    Jarvis,
}
/// The live lease is deliberately non-Clone. The durable queue binding
/// survives owner restarts and must match the original consumer and actor.
pub struct Queue {
    id: Id,
    caller: Caller,
}
impl Drop for Queue {
    fn drop(&mut self) {
        self.caller.engine.0.queues.borrow_mut().remove(&self.id);
    }
}
impl Coordinator {
    pub fn claim_queue(
        &self,
        consumer: Consumer,
        queue: Id,
        principal: ActorId,
        roles: BTreeSet<Id>,
        expires_ms: u64,
        now: u64,
    ) -> Result<Queue> {
        if expires_ms <= now
            || roles.is_empty()
            || roles.iter().any(|r| {
                self.config().roles.get(r).is_none_or(|role| {
                    !role.enabled()
                        || role.invocation == Invocation::Manual
                        || !role.children.is_empty()
                })
            })
        {
            return Err(Error::Denied);
        }
        let mut active = self.0.queues.borrow_mut();
        if active.contains(&queue) {
            return Err(Error::Busy);
        }
        if active.len() >= 32 {
            return Err(Error::Budget);
        }
        let key = digest((
            consumer,
            &queue,
            &principal,
            &self.owner().host,
            &self.owner().workspace,
        ))?;
        let caller = self.client(
            ActorId::new(format!("queue-{key}"))?,
            roles,
            expires_ms,
            false,
        )?;
        caller.check(now)?;
        self.update(|e, t| {
            self.current(t, now)?;
            let identity = digest(("queue", &self.owner().host, &self.owner().workspace, &queue))?;
            e.claim_native(&identity, &key)
        })?;
        active.insert(queue.clone());
        Ok(Queue { id: queue, caller })
    }
    /// Only the coordinator owner sees this admission path. Never take the
    /// confirmation stamp from the task body.
    pub fn accept_queue(
        &self,
        queue: &Queue,
        review: &Preview,
        confirmed: &str,
        now: u64,
    ) -> Result<Receipt> {
        if !self.0.queues.borrow().contains(&queue.id) {
            return Err(Error::StaleOwner);
        }
        self.admit(&queue.caller, review, Some(confirmed), now)
    }
}
impl Queue {
    pub fn review(&self, task: Assignment, target: Option<Id>, now: u64) -> Result<Preview> {
        if !task.context.is_empty() {
            return Err(Error::Denied);
        }
        self.caller.engine.preview(
            &self.caller,
            task,
            Intent::Picked(Choice {
                target,
                override_pin: false,
            }),
            now,
        )
    }
    pub fn receipt(&self, task: &Assignment, now: u64) -> Result<Option<Receipt>> {
        self.caller.lookup(task, now)
    }
    pub fn status(&self, id: &SessionId, now: u64) -> Result<Detail> {
        self.caller.status(id, now)
    }
    pub fn report(&self, id: &SessionId, now: u64) -> Result<Report> {
        self.caller.result(id, now)
    }
    pub fn interrupt(&self, id: &SessionId, nonce: &Id, now: u64) -> Result<u16> {
        self.caller.cancel(id, nonce, now)
    }
    pub fn events(&self, cursor: u64, limit: u16, now: u64) -> Result<super::super::view::Page> {
        self.caller.events(cursor, limit, now)
    }
}
