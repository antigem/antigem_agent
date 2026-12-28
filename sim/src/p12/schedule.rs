use super::*;
pub(super) async fn race(root: &Path, o: &mut Observed, seed: u64) -> Check {
    let cfg = config("https://unused.invalid/chat");
    let lab = Lab::open(root, cfg, Policy::default());
    let parent = id("initial");
    let c = &lab.c;
    c.reserve(&parent, Category::Main, Some(35), false, 1000)
        .unwrap();
    c.attempted(&parent, false, 1000).unwrap();
    c.uploaded(&parent, 1000).unwrap();
    c.settle(&parent, Some(Charge::Reported(35)), 50, 10)
        .unwrap();
    let p = lab.choose(job("review", "review"), None);
    let q = lab.choose(job("explore", "explore"), None);
    let barrier = tokio::sync::Barrier::new(2);
    let release = tokio::sync::Notify::new();
    let review_first = seed % 2 == 0;
    let enter = async |review, proposal: &Preview| {
        barrier.wait().await;
        if review != review_first {
            release.notified().await
        }
        let result = c.admit(&lab.operator, proposal, Some(&proposal.approval), 1002);
        if review == review_first {
            release.notify_one()
        }
        result
    };
    let (a, b) = tokio::join!(enter(true, &p), enter(false, &q));
    let winner = match (a, b) {
        (Ok(w), Err(Error::Budget)) | (Err(Error::Budget), Ok(w)) => w,
        _ => return Err("unserialized reservations".into()),
    };
    o.schedule
        .push(format!("{} admitted first", winner.role.as_str()));
    o.check(
        winner.role == id(if review_first { "review" } else { "explore" }),
        "recorded order matches the requested schedule",
    )?;
    let total = c.totals().unwrap();
    let expected = if seed % 2 == 1 { 40 } else { 30 };
    o.check(
        total.all.reserved == expected && total.all.allocated() <= 100,
        "one committed balance in either release order",
    )?;
    let r = c.schedule(1003).unwrap().run.unwrap();
    r.attempt(1, 1004).unwrap();
    r.upload(1005).unwrap();
    r.settle(Charge::Reported(20), 11, 5, 1006).unwrap();
    r.finish(Outcome::Completed, Findings::default(), None, 1007)
        .unwrap();
    o.check(
        c.totals().unwrap().remaining() == Some(45) && c.totals().unwrap().all.reserved == 0,
        "unused capacity released once",
    )?;
    let owner = c.owner().clone();
    let db = c.database().clone();
    let mut changed = c.config().clone();
    changed.targets.get_mut(&id("beta")).unwrap().disabled = true;
    let mut new_owner = owner;
    new_owner.root = RunId::new("unavailable").unwrap();
    let mut support = lab.local.support(c.config()).unwrap();
    support.remove(&id("beta"));
    let second =
        Coordinator::open(&db, new_owner, changed, support, Privacy::default(), 1008).unwrap();
    let user = second.operator().unwrap();
    let refused = user.proposal(job("review", "refused"), 1009).unwrap();
    o.check(
        refused.resolution.reason == Reason::Unavailable
            && refused.resolution.selected.is_none()
            && second
                .admit(&user, &refused, Some(&refused.approval), 1010)
                .is_err()
            && second.statuses().unwrap().is_empty(),
        "pinned target unavailable, zero fallback requests",
    )?;
    o.simulated_charges = 55;
    o.metrics = json!({"winner":winner.role,"remaining":45,"competingHolds":[40,30],"released":expected-20});
    Ok(())
}
pub(super) fn cooldown(root: &Path, o: &mut Observed) -> Check {
    let mut cfg = config("https://unused.invalid/chat");
    cfg.limits.limit_micros = Some(200);
    cfg.limits.max_attempts = 4;
    for r in cfg.roles.values_mut() {
        r.retries = 1
    }
    let lab = Lab::open(root, cfg, Policy::default());
    let c = &lab.c;
    lab.spawn(&lab.choose(job("explore", "first"), None));
    let b = lab.spawn(&lab.choose(job("review", "second"), None));
    let k = lab.spawn(&lab.choose(job("explore", "other"), Some("gamma")));
    let a = c.schedule(1003).unwrap().run.unwrap();
    a.attempt(1, 1004).unwrap();
    a.rate_limited(1005, 12000).unwrap();
    let other = c.schedule(1006).unwrap().run.unwrap();
    o.check(
        other.id() == &k
            && other.cooldown(1006).unwrap() == 0
            && lab.operator.status(&b, 1006).unwrap().state == State::Queued,
        "unrelated account does not join the shared cooldown",
    )?;
    other.attempt(1, 1006).unwrap();
    other
        .finish(Outcome::Refused, Findings::default(), None, 1010)
        .unwrap();
    let park = c.schedule(6005).unwrap();
    o.check(
        park.run.is_none() && park.wake_ms == Some(13005) && a.cooldown(6005).unwrap() == 7000,
        "one remaining account wake",
    )?;
    o.check(
        a.attempt(2, 13004) == Err(Error::RateLimited) && c.totals().unwrap().all.attempts == 2,
        "early retry does not consume an attempt",
    )?;
    let b = c.schedule(13005).unwrap().run.unwrap();
    a.attempt(2, 13005).unwrap();
    b.attempt(1, 13005).unwrap();
    o.check(
        b.attempt(2, 13006) == Err(Error::Budget) && c.totals().unwrap().all.reserved == 140,
        "tree attempts and original spend reservations survive simultaneous wake",
    )?;
    for r in [a, b] {
        r.upload(13006).unwrap();
        r.settle(Charge::Reported(10), 1, 1, 13007).unwrap();
        r.finish(Outcome::Completed, Findings::default(), None, 13007)
            .unwrap()
    }
    o.simulated_charges = 20;
    o.metrics = json!({"remainingDelay":7000,"otherAccountDelay":0,"usage":c.totals().unwrap()});
    Ok(())
}
pub(super) async fn branch(root: &Path, o: &mut Observed) -> Check {
    let mut cfg = config("https://unused.invalid/chat");
    cfg.limits.depth = 3;
    cfg.roles
        .get_mut(&id("review"))
        .unwrap()
        .children
        .insert(id("explore"));
    cfg.roles
        .get_mut(&id("explore"))
        .unwrap()
        .children
        .insert(id("review"));
    cfg.targets.get_mut(&id("gamma")).unwrap().host = HostId::new("remote").unwrap();
    let lab = Lab::open(root, cfg, Policy::default());
    let bad = lab.choose(job("explore", "forbidden"), Some("gamma"));
    o.check(
        bad.resolution.selected.is_none() && bad.resolution.exclusions.contains_key(&id("gamma")),
        "no implicit local replacement for remote task",
    )?;
    let key = lab.spawn(&lab.choose(job("explore", "parent"), None));
    let a = lab.c.schedule(1003).unwrap().run.unwrap();
    let nested = a.caller(1004).unwrap();
    let p = nested.proposal(job("review", "next"), 1005).unwrap();
    let child = lab
        .c
        .admit(&nested, &p, Some(&p.approval), 1006)
        .unwrap()
        .child;
    let r = lab.c.schedule(1007).unwrap().run.unwrap();
    let call = r.caller(1008).unwrap();
    o.check(
        matches!(
            call.proposal(job("explore", "cycle"), 1008),
            Err(Error::RequestConflict)
        ),
        "trusted lineage rejects a delegation cycle",
    )?;
    let stop = async {
        let pending = lab.c.pending().pop().unwrap();
        assert_eq!(pending.child, child);
        assert_eq!(pending.ancestors[0].id, key);
        assert_eq!(lab.operator.cancel(&key, &id("stop"), 1010).unwrap(), 2);
        assert_eq!(
            lab.c.decide(&actor(), &pending.id, &child, true, 1011),
            Err(Error::StaleReply)
        );
    };
    let (res, ()) = tokio::join!(biased;r.ask("review","one decision".into(),60000),stop);
    o.check(
        res == Err(Error::Cancelled) && lab.c.pending().is_empty(),
        "cancel revokes the descendant's pending decision",
    )?;
    for run in [a, r] {
        run.finish(
            Outcome::Cancelled,
            Findings::default(),
            Some(Error::Cancelled),
            1012,
        )
        .unwrap()
    }
    let h = lab.spawn(&lab.choose(job("explore", "restart"), None));
    let incomplete = lab.c.schedule(1020).unwrap().run.unwrap();
    incomplete.attempt(1, 1021).unwrap();
    incomplete.upload(1022).unwrap();
    drop(incomplete);
    o.check(
        lab.c.resume(&actor(), &h, 1, 1023) == Err(Error::DeliveryUnknown)
            && lab.c.schedule(1023).unwrap().run.is_none(),
        "interrupted upload cannot be replayed",
    )?;
    lab.c
        .reconcile(
            &actor(),
            &h,
            Some(Charge::Unknown(None)),
            Findings::default(),
            1024,
        )
        .unwrap();
    o.check(
        lab.c.totals().unwrap().all.uncertain == 40,
        "unresolved charge conservatively retained",
    )
}

pub(super) async fn pressure(root: &Path, o: &mut Observed) -> Check {
    use antigem_engine::budget::{Kind, MIB};
    use antigem_media::pixels;
    let mut config = config("https://unused.invalid/chat");
    config.limits.limit_micros = Some(200);
    let lab = Lab::open(root, config, Policy::default());
    let pool = lab.c.database().budget();
    let mut ids = vec![];
    for key in ["a", "b", "c", "d"] {
        ids.push(lab.spawn(&lab.choose(job("review", key), None)))
    }
    let a = lab.c.schedule(1003).unwrap().run.unwrap();
    let b = lab.c.schedule(1003).unwrap().run.unwrap();
    let image = crate::p07::image(128, 128, 255);
    let held = pool
        .reserve(
            Kind::Request,
            Some(&lab.parent.binding().session_id),
            12 * MIB,
        )
        .unwrap();
    let active = pool.stats();
    o.check(
        active.active_children == 2
            && lab.c.schedule(1004).unwrap().run.is_none()
            && lab.c.outstanding().unwrap() == 4,
        "two active and two queued under the parent budget",
    )?;
    let control = async {
        assert_eq!(lab.c.pending().len(), 2);
        let fill = pool
            .reserve(Kind::Cache, None, 60 * MIB - pool.stats().current)
            .unwrap();
        assert!(matches!(
            pixels::ingest(&lab.parent, image.as_slice(), Default::default(), false),
            Err(Error::Budget)
        ));
        let full = pool.stats();
        assert_eq!(full.current, 60 * MIB);
        for (i, key) in ids.iter().enumerate() {
            assert_eq!(
                lab.operator
                    .cancel(key, &id(&format!("cancel-{i}")), 1007)
                    .unwrap(),
                1
            )
        }
        drop(fill);
        full
    };
    let (ra, rb, full) = tokio::join!(biased;a.ask("provider_request","a".into(),30000),b.ask("provider_request","b".into(),30000),control);
    o.check(
        ra == Err(Error::Cancelled) && rb == Err(Error::Cancelled),
        "full ordinary pool preserves decision and cancellation capacity",
    )?;
    for active in [a, b] {
        active
            .finish(
                Outcome::Cancelled,
                Findings::default(),
                Some(Error::Cancelled),
                1008,
            )
            .unwrap()
    }
    drop(held);
    let info = pixels::ingest(&lab.parent, image.as_slice(), Default::default(), false).unwrap();
    let preview = pixels::thumbnail(&lab.parent, &info.artifact, 32).unwrap();
    o.check(
        preview.width == 32
            && lab.c.outstanding().unwrap() == 0
            && lab.c.totals().unwrap().all.allocated() == 0
            && pool.stats().active_children == 0,
        "preview succeeds after release and all holds settle",
    )?;
    o.metrics = json!({"queued":2,"peakChildren":full.peak_children,"ordinaryBytes":full.current,"peak":pool.stats().peak,"blocked":pool.stats().blocked,"controlMiB":pool.policy().control_reserve_mib,"receipts":4,"preview":preview.artifact.bytes});
    Ok(())
}
