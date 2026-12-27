use antigem_contract::{Error, SessionId, Status};
use antigem_engine::budget::{Budget, Resources};
use antigem_flow::*;
use antigem_providers::privacy::Privacy;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

fn resolved(limits: Limits) -> (Budget, Resolved) {
    let registry = Registry::from([
        ("search".into(), Access::Read),
        ("read_file".into(), Access::Read),
    ]);
    let mut p = Policy {
        mode: Mode::Code,
        limits,
        ..Policy::default()
    };
    if cfg!(feature = "scripting") {
        p.languages.insert("rhai".into());
    }
    let pool = Budget::new(Resources::default()).unwrap();
    let options = p.resolve(&pool, &registry).unwrap();
    (pool, options)
}
fn plan() -> Value {
    json!({"language":"structured","workflow_id":"find-rust","steps":[{"op":"call","tool":"search","args":{"text":"lib","limit":30},"as":"hits"}],
        "output":{"$":"hits","path":"/matches","pipe":[{"op":"suffix","key":"path","suffix":".rs"},{"op":"project","key":"path"},{"op":"unique"}]}})
}
fn script(source: &str) -> Value {
    json!({"language":"rhai","workflow_id":"find-rust","source":source})
}
fn records() -> Value {
    json!({"matches":[{"path":"lib.rs"},{"path":"notes.md"},{"path":"cli.rs"},{"path":"lib.rs"}]})
}
fn start(input: &Value, limits: Limits) -> (Budget, Worker) {
    let (pool, options) = resolved(limits);
    let plan = options.prepare(input, &Privacy::default()).unwrap();
    let worker = Worker::spawn(
        plan,
        &pool,
        &SessionId::new("fixture").unwrap(),
        Privacy::default(),
    )
    .unwrap();
    (pool, worker)
}
async fn run(input: Value, cap: Limits, allowed: Status) -> ResultData {
    let (pool, mut worker) = start(&input, cap);
    let mut steps = 0;
    let result = loop {
        match tokio::time::timeout(Duration::from_secs(4), worker.next())
            .await
            .unwrap()
            .unwrap()
        {
            WorkerEvent::Batch(batch) => {
                steps += batch.operations.len();
                let responses = batch
                    .operations
                    .iter()
                    .map(|op| Response {
                        number: op.number,
                        status: allowed,
                        data: records(),
                    })
                    .collect();
                batch.respond(responses, Duration::ZERO).unwrap();
            }
            WorkerEvent::Finished(data) => break data,
        }
    };
    assert_eq!(steps, result.metrics.steps as usize);
    drop(worker);
    assert_eq!(pool.stats().current, 0);
    result
}
#[tokio::test]
async fn equivalent_search_and_filters() {
    let mut variants = vec![plan()];
    if cfg!(feature = "scripting") {
        variants.push(script(r#"let hits = tool("search", #{ text: "lib", limit: 30 }); let rs = suffix(get(hits, "/matches"), "path", ".rs"); return unique(project(rs, "path"));"#))
    }
    for input in variants {
        let result = run(input.clone(), Limits::default(), Status::Success).await;
        assert_eq!(result.error, None, "location {:?}", result.location);
        assert_eq!(result.output, Some(json!(["lib.rs", "cli.rs"])));
        assert_eq!(result.metrics.steps, 1);
        let blocked = run(input, Limits::default(), Status::Blocked).await;
        assert_eq!(blocked.error, Some(Error::Denied));
        assert!(blocked.output.is_none());
    }
}
#[tokio::test]
async fn ordered_parallel_and_condition() {
    let each = json!({"tool":"read_file","args":{"path":"sample"}});
    let mut variants = vec![json!({"workflow_id":"two","language":"structured","steps":[
        {"op":"parallel","calls":[each,each],"as":"out"},
        {"op":"require","value":{"$":"out","pipe":[{"op":"length"},{"op":"equals","value":2}]}}],
        "output":{"$":"out","path":"/1/matches/0/path"}})];
    if cfg!(feature = "scripting") {
        variants.push(script(r#"let out=parallel([#{tool:"read_file",args:#{path:"sample"}},#{tool:"read_file",args:#{path:"sample"}}]); require(length(out)==2); return get(out,"/1/matches/0/path");"#));
    }
    for input in variants {
        let data = run(input, Limits::default(), Status::Success).await;
        assert_eq!(data.error, None, "location {:?}", data.location);
        assert_eq!(data.output, Some(json!("lib.rs")));
        assert_eq!(data.metrics.max_batch, 2);
    }
}
#[tokio::test]
async fn worker_cancellation_and_approval_expiry() {
    let (_, mut worker) = start(&plan(), Limits::default());
    let WorkerEvent::Batch(pending) = worker.next().await.unwrap() else {
        panic!()
    };
    worker.cancellation().cancel();
    let WorkerEvent::Finished(data) = worker.next().await.unwrap() else {
        panic!()
    };
    assert_eq!(data.error, Some(Error::Cancelled));
    drop(pending);
    let (_, mut worker) = start(
        &plan(),
        Limits {
            approval_ms: 1,
            ..Default::default()
        },
    );
    let WorkerEvent::Batch(pending) = worker.next().await.unwrap() else {
        panic!()
    };
    assert_eq!(
        pending.respond(
            vec![Response {
                number: 1,
                status: Status::Success,
                data: records()
            }],
            Duration::from_secs(2)
        ),
        Err(Error::Expired)
    );
    let now = Instant::now();
    drop(worker);
    assert!(now.elapsed() < Duration::from_secs(1));
}
#[tokio::test]
async fn scope_budget_and_private_output() {
    let (_, options) = resolved(Limits::default());
    for tool in [
        "eval",
        "execute_workflow",
        "read_output",
        "run_process",
        "delegate",
        "missing",
    ] {
        let mut input = plan();
        input["steps"][0]["tool"] = json!(tool);
        assert!(matches!(
            options.prepare(&input, &Privacy::default()),
            Err(Error::Denied)
        ))
    }
    let mut guard = Privacy::default();
    guard.register("sensitive-source".into()).unwrap();
    let mut private = plan();
    private["output"] = json!("sensitive-source");
    assert!(matches!(
        options.prepare(&private, &guard),
        Err(Error::Denied)
    ));
    let result = run(
        plan(),
        Limits {
            data_bytes: 1024,
            ..Default::default()
        },
        Status::Success,
    )
    .await;
    assert_eq!(result.error, Some(Error::Budget));
    let mut missing = plan();
    missing["output"] = json!({"$":"absent"});
    assert!(matches!(
        options.prepare(&missing, &guard),
        Err(Error::InvalidMessage)
    ));
}
#[cfg(feature = "scripting")]
#[tokio::test]
async fn no_dynamic_execution_or_recursive_call() {
    for source in [
        r#"eval("bad")"#,
        r#"import "x" as x;"#,
        r#"fn f(){ f(); } f();"#,
        r#"try { tool("search", #{}); } catch(e) { return 1; }"#,
        r#"tool("execute_workflow", #{})"#,
        r#"print("private")"#,
        r#"let n = ;"#,
        r#"read_file("/etc/passwd")"#,
    ] {
        let data = run(script(source), Limits::default(), Status::Blocked).await;
        assert_ne!(data.error, None);
        assert_eq!(data.metrics.steps, 0);
    }
    let data = run(
        script("loop {}"),
        Limits {
            operations: 256,
            ..Default::default()
        },
        Status::Success,
    )
    .await;
    assert_eq!(data.error, Some(Error::Budget));
    let data = run(
        script(r#"let s="xx"; loop { s+=s; }"#),
        Limits {
            string_bytes: 256,
            ..Default::default()
        },
        Status::Success,
    )
    .await;
    assert!(data.error.is_some());
}
#[cfg(not(feature = "scripting"))]
#[test]
fn disabled_interpreter_rejects_source() {
    let (_, options) = resolved(Limits::default());
    assert!(options.prepare(&script("1"), &Privacy::default()).is_err());
}

#[cfg(feature = "scripting")]
#[tokio::test]
async fn bound_parser_and_data_expansion_before_effects() {
    for source in [
        format!("return {}1{};", "(".repeat(2500), ")".repeat(2500)),
        format!("return {}1;", "1+".repeat(4000)),
        "let value=0;".repeat(850),
        "let a=1; // line\n tool(\"search\", #{}); a.bad();".into(),
    ] {
        let data = run(script(&source), Limits::default(), Status::Success).await;
        assert!(data.error.is_some());
        assert_eq!(data.metrics.steps, 0);
    }
    let budget = run(
        script("let x=1; return x;"),
        Limits {
            compiled_nodes: 1,
            ..Limits::default()
        },
        Status::Success,
    )
    .await;
    assert_eq!(budget.error, Some(Error::Budget));
    let success = run(
        script(r#"let x="🎯";return x;"#),
        Limits::default(),
        Status::Success,
    )
    .await;
    assert_eq!(success.output, Some(json!("🎯")));
}
#[test]
fn stepped_limits_and_worker_cap_are_independent() {
    let (pool, options) = resolved(Limits {
        data_bytes: 1024,
        ..Default::default()
    });
    let chat = SessionId::new("test").unwrap();
    let start = || {
        let job = options.prepare(&plan(), &Privacy::default()).unwrap();
        Worker::spawn(job, &pool, &chat, Privacy::default())
    };
    let hold: Vec<_> = (0..4).map(|_| start().unwrap()).collect();
    assert_eq!(pool.stats().workflow_workers, 4);
    assert!(matches!(start(), Err(Error::Busy)));
    drop(hold);
    assert_eq!(pool.stats().workflow_workers, 0);
    assert_eq!(pool.stats().current, 0);
    let (_, limited) = resolved(Limits {
        compiled_nodes: 1,
        ..Default::default()
    });
    assert!(matches!(
        limited.prepare(&plan(), &Privacy::default()),
        Err(Error::Budget)
    ));
}
#[tokio::test]
async fn forwarded_results_are_deny_by_default() {
    let mut policy = Policy {
        mode: Mode::Code,
        external: true,
        ..Default::default()
    };
    policy.tools.insert("lookup".into());
    let pool = Budget::new(Resources::default()).unwrap();
    let registry = Registry::from([
        ("lookup".into(), Access::RemoteRead),
        ("search".into(), Access::Read),
    ]);
    let options = policy.resolve(&pool, &registry).unwrap();
    let value = json!({"workflow_id":"private","language":"structured","steps":[{"op":"call","tool":"search","args":{},"as":"a"},
        {"op":"call","tool":"lookup","args":{"query":{"$":"a","path":"/text"}},"as":"b"}],"output":{"$":"b"}});
    let job = options.prepare(&value, &Privacy::default()).unwrap();
    let mut worker = Worker::spawn(
        job,
        &pool,
        &SessionId::new("chat").unwrap(),
        Privacy::default(),
    )
    .unwrap();
    let WorkerEvent::Batch(batch) = worker.next().await.unwrap() else {
        panic!()
    };
    batch
        .respond(
            vec![Response {
                number: 1,
                status: Status::Success,
                data: json!({"text":"local data"}),
            }],
            Duration::ZERO,
        )
        .unwrap();
    let WorkerEvent::Finished(outcome) = worker.next().await.unwrap() else {
        panic!("data escaped")
    };
    assert_eq!(outcome.error, Some(Error::Denied));
    assert_eq!(outcome.metrics.steps, 1);
}

#[tokio::test]
async fn published_examples_use_current_schema() {
    let config: Value =
        serde_json::from_str(include_str!("../../examples/workflows.json")).unwrap();
    let p: Policy = serde_json::from_value(config["models"]["fixture"].clone()).unwrap();
    let host = Registry::from([("search".into(), Access::Read)]);
    let resolved = p
        .resolve(&Budget::new(Resources::default()).unwrap(), &host)
        .unwrap();
    let input: Value =
        serde_json::from_str(include_str!("../../examples/workflow-search.json")).unwrap();
    let job = resolved.prepare(&input, &Privacy::default()).unwrap();
    assert_eq!(job.id().as_str(), "session-references");
    let answer = run(input, p.limits, Status::Success).await;
    assert_eq!(answer.output, Some(json!(["lib.rs", "cli.rs"])));
    if cfg!(feature = "scripting") {
        let from_script = run(
            script(include_str!("../../examples/workflow-search.rhai")),
            p.limits,
            Status::Success,
        )
        .await;
        assert_eq!(answer.output, from_script.output);
    }
}

#[tokio::test]
async fn output_limit_and_approval_clock_are_distinct() {
    let mut oversized = plan();
    oversized["output"] = json!("x".repeat(128));
    let result = run(
        oversized,
        Limits {
            result_bytes: 64,
            ..Default::default()
        },
        Status::Success,
    )
    .await;
    assert_eq!(result.error, Some(Error::TooLarge));
    assert!(result.output.is_none());
    for wait in [Duration::ZERO, Duration::from_millis(70)] {
        let (_, mut worker) = start(
            &plan(),
            Limits {
                active_ms: 100,
                ..Default::default()
            },
        );
        let WorkerEvent::Batch(batch) = worker.next().await.unwrap() else {
            panic!()
        };
        tokio::time::sleep(Duration::from_millis(125)).await;
        batch
            .respond(
                vec![Response {
                    number: 1,
                    status: Status::Success,
                    data: records(),
                }],
                wait,
            )
            .unwrap();
        let WorkerEvent::Finished(data) = worker.next().await.unwrap() else {
            panic!()
        };
        if wait.is_zero() {
            assert_eq!(data.error, Some(Error::Timeout))
        } else {
            assert_eq!(data.metrics.approval_ms, 70);
            assert_eq!(data.error, None)
        }
    }
}
