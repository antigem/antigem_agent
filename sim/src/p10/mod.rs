use super::*;
use antigem_contract::*;
use antigem_engine::{
    Call, Clock, Frame, Memory, Review, Session, State, Tools,
    budget::{Budget, Kind, MIB},
    steps::Steps,
};
use antigem_flow::{
    self as flow, Access, Language, Limits, Mode, Policy, Resolved, Response, Worker, WorkerEvent,
};
use antigem_providers::{
    editor::{Price, Units},
    plan::{Preparation, Preset, Profile},
    privacy::Privacy,
    wire::decode::Decoder,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::time::timeout;
mod corpus;
mod recovery;

fn actor() -> ActorId {
    ActorId::new("operator").unwrap()
}
fn id(name: &str) -> RequestId {
    RequestId::new(name).unwrap()
}
fn binding() -> Binding {
    let data: Value = serde_json::from_str(include_str!("../../../examples/replay.json")).unwrap();
    let mut b: Binding = serde_json::from_value(data["binding"].clone()).unwrap();
    b.owner_generation = 1;
    b
}
fn submit<S: antigem_engine::SessionStore>(s: &mut Session<S>, action: Action) -> Receipt {
    let b = s.binding();
    s.submit(
        &actor(),
        &Command {
            schema_version: VERSION,
            expected_owner_generation: b.owner_generation,
            thread_id: b.thread_id.clone(),
            session_id: b.session_id.clone(),
            client_request_id: id(&format!("q-{}", s.cursor())),
            action,
        },
        Clock::default(),
    )
    .unwrap()
}
fn approve<S: antigem_engine::SessionStore>(s: &mut Session<S>, run_id: &RunId) {
    let State::Waiting(decision_id) = s.state() else {
        panic!("missing decision")
    };
    submit(
        s,
        Action::Decide {
            run_id: run_id.clone(),
            decision_id,
            allow: true,
        },
    );
}
struct Registry;
impl Tools for Registry {
    fn review(&mut self, c: &Call) -> Review {
        match c.name.as_str() {
            "execute_workflow" => Review::Confirm("Inspect plan".into()),
            "update" if c.arguments["allowed"] == true => {
                Review::Confirm("Approve one write".into())
            }
            "sample" | "records" | "endpoint" => Review::Read,
            _ => Review::Deny,
        }
    }
}
fn options(mode: Mode, limits: Limits) -> (Policy, Resolved) {
    let registry = flow::Registry::from([
        ("sample".into(), Access::Read),
        ("records".into(), Access::Read),
        ("endpoint".into(), Access::RemoteRead),
        ("update".into(), Access::Write),
    ]);
    let policy = Policy {
        mode,
        languages: BTreeSet::from(["structured".into(), "rhai".into()]),
        tools: registry.keys().cloned().collect(),
        direct: BTreeSet::from(["sample".into()]),
        limits,
        writes: true,
        external: true,
        forward_data: true,
    };
    let resolved = policy.resolve(&Budget::process(), &registry).unwrap();
    (policy, resolved)
}
pub(super) fn run(case: &Case, root: &Path, o: &mut Observed) -> Check {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            match case.id.as_str() {
                "workflow-corpus" => corpus::run(o).await,
                "workflow-limits" => limits(o).await,
                "workflow-recovery" => recovery::run(root, o).await,
                "workflow-pressure" => pressure(o).await,
                _ => Err("unexpected workflow".into()),
            }
        })
}
async fn script(text: &str, limits: Limits) -> flow::ResultData {
    let (_, resolved) = options(Mode::Code, limits);
    let plan = resolved
        .prepare(
            &json!({"workflow_id":"blocked","language":"rhai","source":text}),
            &Privacy::default(),
        )
        .unwrap();
    let mut worker = Worker::spawn(
        plan,
        &Budget::process(),
        &binding().session_id,
        Privacy::default(),
    )
    .unwrap();
    let event = timeout(Duration::from_secs(3), worker.next())
        .await
        .unwrap()
        .unwrap();
    let WorkerEvent::Finished(data) = event else {
        panic!("escaped work")
    };
    data
}
async fn limits(o: &mut Observed) -> Check {
    let start = Instant::now();
    let mut errors = vec![];
    for source in [
        "let x = ;",
        "fn cycle(){ cycle(); } cycle();",
        "import \"hidden\" as hidden;",
        "eval(\"1\")",
        "try { tool(\"update\", #{}); } catch(e) { return 0; }",
        "tool(\"execute_workflow\", #{})",
        "tool(\"run_process\", #{})",
        "let a=#{}; a.x=1;",
        "tool(\"sample\", #{}); unknown();",
        "loop {}",
        "let a=[1]; loop {a=[a,a];}",
    ] {
        let data = script(
            source,
            Limits {
                operations: 700,
                ..Default::default()
            },
        )
        .await;
        o.check(
            data.error.is_some() && data.output.is_none() && data.metrics.steps == 0,
            "rejected script has no observable effect",
        )?;
        errors.push(data.error)
    }
    let after = script("return 42;", Limits::default()).await;
    o.check(
        after.output == Some(json!(42)),
        "fresh worker after rejection",
    )?;
    let (_, p) = options(
        Mode::Code,
        Limits {
            parallel: 2,
            ..Default::default()
        },
    );
    let attempt = json!({"workflow_id":"x","language":"structured","steps":[{"op":"parallel","as":"rows","calls":[{"tool":"update","args":{"allowed":true}}]}],"output":1});
    o.check(
        matches!(p.prepare(&attempt, &Privacy::default()), Err(Error::Denied)),
        "writes cannot hide inside parallel reads",
    )?;
    o.metrics = json!({"syntaxAndLimitFailures":errors,"elapsedUs":start.elapsed().as_micros() as u64,"retriedEffects":0});
    Ok(())
}
async fn pressure(o: &mut Observed) -> Check {
    let pool = Budget::process();
    let sid = binding().session_id;
    let before = pool.stats().current;
    let (_, policy) = options(Mode::Hybrid, Limits::default());
    let plan = || {
        policy.prepare(&json!({"workflow_id":"pressure","language":"rhai","source":"tool(\"sample\", #{})"}),&Privacy::default()).unwrap()
    };
    let mut worker = Worker::spawn(plan(), &pool, &sid, Privacy::default()).unwrap();
    let WorkerEvent::Batch(batch) = worker.next().await.unwrap() else {
        return Err("no synthetic tool".into());
    };
    let peak = pool.stats().current;
    o.check(
        matches!(
            Worker::spawn(plan(), &pool, &sid, Privacy::default()),
            Err(Error::Budget)
        ),
        "no per-worker pool multiplication",
    )?;
    let full = pool.reserve(Kind::Cache, None, 60 * MIB - peak).unwrap();
    let start = Instant::now();
    worker.cancellation().cancel();
    let WorkerEvent::Finished(done) = worker.next().await.unwrap() else {
        return Err("worker did not stop".into());
    };
    drop(batch);
    drop(worker);
    drop(full);
    let cancel = start.elapsed();
    o.check(
        done.error == Some(Error::Cancelled)
            && cancel < Duration::from_secs(1)
            && pool.stats().current == before,
        "bounded stop and all leases released at capacity",
    )?;
    for _ in 0..50 {
        let result = script("let x=0;while x<5 { x+=1; } return x;", Limits::default()).await;
        assert_eq!(result.output, Some(json!(5)));
    }
    let status = fs::read_to_string("/proc/self/status").unwrap();
    let rss = status
        .lines()
        .find(|l| l.starts_with("VmHWM:"))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse::<u64>()
        .unwrap();
    o.check(
        rss < 128 * 1024 && pool.stats().current == 0,
        "no retained interpreter or response data",
    )?;
    o.metrics = json!({"peakKiB":rss,"trackedPeak":pool.stats().peak,"stopUs":cancel.as_micros() as u64,"cycles":50});
    Ok(())
}
