//! Nested workflow effects share the active owner's fence, never the outer
//! approval. The parent permit stays borrowed for every issued step.
use super::*;
pub struct Steps<'a> {
    parent: &'a Permit,
    next: u16,
    maximum: u16,
    approval_ms: u64,
}
pub struct Checked<'a> {
    parent: &'a Permit,
    call: Call,
    effect: EffectId,
    review: Review,
    decision: DecisionId,
    deadline: u64,
}
pub struct StepPermit<'a> {
    _parent: &'a Permit,
    inner: Permit,
}
impl StepPermit<'_> {
    pub fn permit(&self) -> &Permit {
        &self.inner
    }
}
impl<'a> Steps<'a> {
    pub fn start(parent: &'a Permit, maximum: u16, approval_ms: u64, now: Clock) -> Result<Self> {
        if parent.call().name != "execute_workflow"
            || !parent.approved(now)
            || !(1..=64).contains(&maximum)
            || !(1..=60000).contains(&approval_ms)
        {
            return Err(Error::Denied);
        }
        Ok(Self {
            parent,
            next: 1,
            maximum,
            approval_ms,
        })
    }
    pub fn inspect(
        &mut self,
        number: u16,
        call: &Call,
        tools: &mut impl Tools,
        now: Clock,
    ) -> Result<Checked<'a>> {
        if number != self.next
            || number > self.maximum
            || matches!(
                call.name.as_str(),
                "execute_workflow" | "run_process" | "git" | "spawn_agent"
            )
        {
            return Err(Error::Denied);
        }
        encode(call)?;
        let effect = EffectId::new(format!("{}-step-{number}", self.parent.effect().as_str()))?;
        let decision = DecisionId::new(format!("{}-decision", effect.as_str()))?;
        self.next += 1;
        Ok(Checked {
            parent: self.parent,
            call: call.clone(),
            effect,
            decision,
            review: tools.review_at(call, now),
            deadline: now
                .monotonic_ms
                .saturating_add(self.approval_ms.min(tools.approval_ms())),
        })
    }
}
impl<'a> Checked<'a> {
    pub fn decision(&self) -> &DecisionId {
        &self.decision
    }
    pub fn effect(&self) -> &EffectId {
        &self.effect
    }
    pub fn review(&self) -> &Review {
        &self.review
    }
    pub fn remaining(&self, now: Clock) -> u64 {
        self.deadline.saturating_sub(now.monotonic_ms)
    }
    pub fn authorize(
        self,
        actor: &ActorId,
        answer: Option<(&DecisionId, bool)>,
        now: Clock,
    ) -> Result<StepPermit<'a>> {
        if actor != self.parent.actor() {
            return Err(Error::WrongBinding);
        }
        if self.remaining(now) == 0 {
            return Err(Error::Expired);
        }
        let approved = match (self.review, answer) {
            (Review::Read, None) => false,
            (Review::Confirm(_), Some((id, true))) if id == &self.decision => true,
            _ => return Err(Error::Denied),
        };
        Ok(StepPermit {
            _parent: self.parent,
            inner: Permit {
                _fence: None,
                actor: actor.clone(),
                effect: self.effect,
                call: Arc::new(self.call),
                binding: self.parent.binding().clone(),
                approved,
                deadline: self.deadline,
            },
        })
    }
}
