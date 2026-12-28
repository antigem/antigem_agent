//! Optional native side transport. Neither the snapshot nor the response
//! is an engine command. A withdrawn viewer closes the one live ticket.
use super::*;
use antigem_native::{
    helper::{self, Helper},
    http::{Client, Notice},
};
use antigem_providers::{editor::OperationKind, recovery::Stage};
use antigem_store::context::Purpose;
use std::{rc::Rc, time::Duration};
use tokio::{
    sync::{mpsc, watch},
    time::Instant,
};

pub struct SideReview {
    viewer: Viewer,
    client: Rc<Client>,
    request: helper::Preview,
    cancelled: watch::Receiver<()>,
    deadline: Instant,
    revision: u64,
    epoch: u64,
    key: RequestId,
    start: Clock,
    created: Instant,
}
impl SideReview {
    pub fn preview(&self) -> Result<String> {
        if self.cancelled.has_changed().is_err() || Instant::now() >= self.deadline {
            return Err(Error::Expired);
        }
        self.request.plan().approval_text(MAX_MESSAGE)
    }
}
pub struct SideTask {
    review: SideReview,
    store: SqlStore,
    spend: Spend,
}
impl Backend {
    pub fn cancel_side(&mut self) {
        self.side = None
    }
    pub fn review_side(
        &mut self,
        v: &Viewer,
        client: Rc<Client>,
        question: &str,
        now: Clock,
    ) -> Result<SideReview> {
        self.current(v)?;
        if !self.enabled || self.profile.preset == Preset::Blank {
            return Err(Error::Denied);
        }
        if self.profile.credential.is_some() && self.vault.is_none() {
            return Err(Error::Authentication);
        }
        if self
            .side
            .as_ref()
            .is_some_and(|(s, end)| !s.is_closed() && Instant::now() < *end)
        {
            return Err(Error::Busy);
        }
        let p = helper::isolated(&self.profile, OperationKind::Side)?;
        self.store().allow_side_destination(&p)?;
        self.store().ensure_fresh(now.unix_ms)?;
        let snap = self
            .store()
            .snapshot(Purpose::Side, true, 8192, &self.privacy)?;
        let policy = self.context()?.1;
        let request = Helper {
            profile: &p,
            privacy: &self.privacy,
            generation: self.caps.generation,
            now: client.now(),
            session: &self.binding().session_id,
            max_bytes: policy.side_max_bytes,
        }
        .prepare_versioned(&snap.text, question, p.credential.as_ref().and(self.vault))?;
        let (tx, cancelled) = watch::channel(());
        let created = Instant::now();
        let deadline = created + Duration::from_secs(policy.side_ttl_s.into());
        self.side = Some((tx, deadline));
        Ok(SideReview {
            viewer: v.clone(),
            client,
            request,
            cancelled,
            deadline,
            created,
            revision: snap.policy_revision,
            epoch: snap.epoch,
            key: RequestId::new(random_id("side")?)?,
            start: now,
        })
    }
    pub fn approve_side(&self, v: &Viewer, review: SideReview) -> Result<SideTask> {
        self.current(v)?;
        if review.viewer != *v || !self.enabled {
            return Err(Error::Denied);
        }
        self.store().guard_context(review.revision, review.epoch)?;
        Ok(SideTask {
            review,
            store: self.store().clone(),
            spend: self.spend.clone(),
        })
    }
}
impl SideTask {
    pub async fn run(self) -> Result<helper::Answer> {
        let SideReview {
            request,
            client,
            mut cancelled,
            deadline,
            revision,
            epoch,
            key,
            start,
            created,
            ..
        } = self.review;
        let (_tx, mut control) = mpsc::channel(1);
        let check = || {
            self.store.guard_context(revision, epoch)?;
            self.store.ensure_fresh(
                start
                    .unix_ms
                    .saturating_add(created.elapsed().as_millis() as u64),
            )
        };
        let run = request.send_observed(
            &client,
            &self.spend,
            &key,
            &mut control,
            |_| {},
            |notice| {
                if matches!(notice, Notice::Progress(Stage::Upload)) {
                    check()?
                }
                Ok(())
            },
        );
        tokio::select! {
            biased;
            _=cancelled.changed()=>Err(Error::Cancelled),
            _=tokio::time::sleep_until(deadline)=>Err(Error::Expired),
            result=run=>{check()?;result}
        }
    }
}
