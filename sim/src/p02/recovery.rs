use super::*;
use antigem_providers::recovery::*;
use std::time::SystemTime;

pub(super) fn run(c: &Case, seed: u64, o: &mut Observed) -> Check {
    let policy = Policy {
        max_retries: 2,
        jitter_percent: 0,
        overall_timeout_ms: 60000,
        ..Default::default()
    };
    let fresh = || Operation::new(policy.clone(), 0, 3, seed).unwrap();
    let network = Failure::new(Class::Network, Delivery::Unsent);
    let rejected = Failure::new(Class::Provider, Delivery::Rejected);
    let mut a = fresh();
    let mut starts = vec![];
    let mut now = 0;
    let mut accepted = 0;
    let mut usage = 0;
    for n in 1..=3 {
        o.check(a.start(now) == Ok(n), "attempt numbering")?;
        starts.push(now);
        o.requests += 1;
        if n == 3 {
            accepted += 1;
            usage += decode_chunks(SIMPLE.as_bytes(), 6, false)
                .unwrap()
                .iter()
                .filter(|f| matches!(f, Frame::Usage { .. }))
                .count();
            o.simulated_charges += 1;
            a.stop();
            break;
        }
        let Next::Retry {
            at,
            ask: false,
            refresh: false,
        } = a.failure(rejected, now)
        else {
            return Err("safe retry".into());
        };
        now = at;
    }
    o.schedule.push(format!("attempt starts {starts:?}"));
    o.check(
        c.expect["startsMs"] == json!(starts)
            && accepted == 1
            && usage == 1
            && a.next_wake().is_none()
            && a.start(30000).is_err(),
        "exact approved work and deadlines",
    )?;
    let mut zero = Operation::new(
        Policy {
            max_retries: 0,
            ..policy.clone()
        },
        0,
        3,
        seed,
    )
    .unwrap();
    zero.start(0).unwrap();
    o.check(
        matches!(zero.failure(rejected, 0), Next::Stop(_))
            && zero.next_wake().is_none()
            && zero.attempts() == 1,
        "zero retries no wakeup",
    )?;
    o.requests += 1;
    for (text, expected) in [
        ("12", 12000),
        ("Thu, 01 Jan 1970 00:00:12 GMT", 12000),
        ("bad", 1000),
        ("75", 75000),
        ("999999999999999999999999", u64::MAX),
    ] {
        let mut a = fresh();
        a.start(0).unwrap();
        o.requests += 1;
        let mut rate = Failure::new(Class::Rate, Delivery::Rejected);
        if let Hint::Delay(ms) = retry_after(Some(text), SystemTime::UNIX_EPOCH) {
            rate.retry_after_ms = ms
        }
        let next = a.failure(rate, 0);
        if expected >= 60000 {
            o.check(
                next == Next::Stop(Error::Timeout) && a.next_wake().is_none(),
                "deadline beats cooldown",
            )?
        } else {
            o.check(
                a.next_wake() == Some(expected)
                    && a.start(expected - 1) == Err(Error::Busy)
                    && a.start(expected) == Ok(2),
                "server and local timing",
            )?;
            o.requests += 1;
            a.stop();
        }
        o.schedule.push(format!("rate {text} -> {next:?}"));
    }
    let p = Policy {
        jitter_percent: 100,
        ..policy.clone()
    };
    for s in [seed, seed.wrapping_add(1)] {
        let jitter = || {
            let mut op = Operation::new(p.clone(), 0, 3, s).unwrap();
            op.start(0).unwrap();
            op.failure(network, 0)
        };
        let next = jitter();
        o.check(
            next == jitter() && matches!(next, Next::Retry { at: 10..=1000, .. }),
            "seeded jitter bounds",
        )?;
        o.schedule.push(format!("jitter {s} -> {next:?}"));
    }
    let mut op = Operation::new(p, 0, 3, seed).unwrap();
    op.start(0).unwrap();
    op.failure(
        Failure {
            retry_after_ms: 12000,
            ..rejected
        },
        0,
    );
    o.check(
        op.next_wake() == Some(12000),
        "jitter never shortens server wait",
    )?;
    for action in 0..3 {
        let mut op = fresh();
        op.start(0).unwrap();
        op.failure(network, 0);
        match action {
            0 => op.cancel(),
            1 => op.revoke(),
            _ => op.disable_retries(),
        }
        o.check(
            op.start(100000).is_err() && op.next_wake().is_none(),
            "countdown cancelled",
        )?;
    }
    let timers = Policy {
        attempt_timeout_ms: 20000,
        first_event_timeout_ms: Some(9000),
        headers_timeout_ms: Some(7000),
        stream_idle_timeout_ms: Some(5000),
        slow_warning_ms: Some(3000),
        upload_idle_timeout_ms: Some(6000),
        ..policy.clone()
    };
    let mut op = Operation::new(timers, 0, 3, seed).unwrap();
    op.offline(0).unwrap();
    o.check(
        op.attempts() == 0 && op.deadline() == (30000, Stage::Offline),
        "offline wait outside attempts",
    )?;
    op.start(1).unwrap();
    o.check(op.deadline() == (10001, Stage::Connect), "connection timer")?;
    op.progress(Stage::Upload, 2);
    o.check(op.deadline() == (6002, Stage::Upload), "upload timer")?;
    op.progress(Stage::Headers, 3);
    o.check(op.deadline() == (7003, Stage::Headers), "headers timer")?;
    op.progress(Stage::FirstEvent, 10);
    let mut decoder = Decoder::new(true, 1024, Privacy::default());
    for now in [100, 3003, 8000, 9003] {
        let ping = decoder.feed(b": ping\n\n").unwrap();
        if ping.progress {
            op.progress(Stage::StreamIdle, now)
        }
        o.check(
            op.warn(now) == (now == 3003),
            "one warning despite heartbeats",
        )?;
    }
    o.check(
        op.deadline() == (9003, Stage::FirstEvent)
            && op
                .clone()
                .failure(Failure::new(Class::Network, Delivery::Unknown), 9003)
                == Next::Review,
        "ping cannot extend first-event",
    )?;
    for now in [4001, 8001, 12001, 16001] {
        op.progress(Stage::StreamIdle, now);
    }
    o.check(
        op.deadline() == (20001, Stage::Attempt),
        "attempt wins continuous progress",
    )?;
    o.check(
        op.extend(17000, 5000).is_ok()
            && op.extend(17001, 5000).is_err()
            && op.deadline().0 == 25001,
        "one extension",
    )?;
    for class in [
        Class::Quota,
        Class::Credential,
        Class::Certificate,
        Class::Invalid,
    ] {
        let mut a = fresh();
        a.start(0).unwrap();
        o.check(
            matches!(
                a.failure(Failure::new(class, Delivery::Rejected), 0),
                Next::Stop(_)
            ),
            "permanent failure",
        )?;
        o.requests += usize::from(class != Class::Certificate);
    }
    let mut expired = Failure::new(Class::ExpiredCredential, Delivery::Rejected);
    expired.refresh_available = true;
    let mut a = fresh();
    a.start(0).unwrap();
    o.check(
        matches!(a.failure(expired, 0), Next::Retry { refresh: true, .. })
            && a.start(1000) == Ok(2)
            && a.failure(expired, 1000) == Next::Stop(Error::Authentication),
        "one authorized refresh",
    )?;
    o.requests += 2;
    let mut a = fresh();
    a.start(0).unwrap();
    let unknown = Failure::new(Class::Network, Delivery::Unknown);
    o.check(
        a.clone().failure(unknown, 0) == Next::Review
            && a.clone().failure(
                Failure {
                    lookup_available: true,
                    ..unknown
                },
                0,
            ) == Next::Lookup,
        "unknown charge review and status lookup",
    )?;
    let safe = Failure::new(Class::Network, Delivery::Deduplicated { valid_until: 5000 });
    let mut late = a.clone();
    late.failure(safe, 0);
    o.check(
        late.start(5000) == Err(Error::Timeout),
        "expiry checked again",
    )?;
    let mut ledger = std::collections::BTreeSet::new();
    let key = RequestId::new("operation-1").unwrap();
    ledger.insert(key.clone());
    o.check(
        matches!(a.failure(safe, 0), Next::Retry { .. })
            && a.start(1000) == Ok(2)
            && !ledger.insert(key),
        "guaranteed operation settles once",
    )?;
    o.requests += 2;
    o.simulated_charges += ledger.len() as u64;
    let mut ask = Operation::new(
        Policy {
            mode: Mode::Ask,
            ..policy
        },
        0,
        3,
        seed,
    )
    .unwrap();
    ask.start(0).unwrap();
    ask.failure(network, 0);
    o.check(
        ask.start(1000) == Err(Error::Busy)
            && ask.approve_retry().is_ok()
            && ask.start(1000) == Ok(2),
        "ask mode gates retry",
    )?;
    o.metrics = json!({"primary":{"received":3,"accepted":accepted,"charges":1,"usageSettlements":usage},"clock":"virtual ms"});
    Ok(())
}
