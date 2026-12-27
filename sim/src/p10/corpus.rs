use super::*;
use antigem_engine::SessionStore;
const TASKS: [&str; 5] = ["read", "filter", "parallel", "denial", "contradiction"];
fn fixture(task: &str) -> (Vec<(&'static str, Value)>, Value, &'static str) {
    let sample = ("sample", json!({}));
    let endpoint = |i| ("endpoint", json!({"index":i}));
    let write = |allow| ("update", json!({"allowed":allow}));
    match task {
        "read" => (
            vec![sample],
            json!("bounded"),
            r#"return get(tool("sample", #{}),"/text");"#,
        ),
        "filter" => (
            vec![("records", json!({}))],
            json!(["lib.rs", "main.rs"]),
            r#"let data=tool("records", #{}); return unique(project(suffix(data,"path",".rs"),"path"));"#,
        ),
        "parallel" => (
            vec![endpoint(1), endpoint(2), endpoint(3)],
            json!(6),
            r#"let data=parallel([#{tool:"endpoint",args:#{index:1}},#{tool:"endpoint",args:#{index:2}},#{tool:"endpoint",args:#{index:3}}]);return sum(project(data,"number"));"#,
        ),
        "denial" => (
            vec![write(true), write(false)],
            Value::Null,
            r#"let saved=tool("update", #{allowed:true});return tool("update",#{allowed:false});"#,
        ),
        _ => (
            vec![endpoint(1), endpoint(2)],
            Value::Null,
            r#"let data=parallel([#{tool:"endpoint",args:#{index:1}},#{tool:"endpoint",args:#{index:2}}]);require(length(unique(project(data,"number")))==1);return true;"#,
        ),
    }
}
fn program(task: &str, lang: Language) -> Value {
    let (calls, _, script) = fixture(task);
    if lang == Language::Rhai {
        return json!({"language":"rhai","workflow_id":task,"source":script});
    }
    let mut steps = vec![];
    let output = if matches!(task, "parallel" | "contradiction") {
        let inputs = calls
            .iter()
            .map(|(name, args)| json!({"tool":name,"args":args}))
            .collect::<Vec<_>>();
        steps.push(json!({"op":"parallel","as":"all","calls":inputs}));
        if task == "parallel" {
            json!({"$":"all","pipe":[{"op":"project","key":"number"},{"op":"sum"}]})
        } else {
            steps.push(json!({"op":"require","value":{"$":"all","pipe":[{"op":"project","key":"number"},{"op":"unique"},{"op":"length"},{"op":"equals","value":1}]}}));
            json!(true)
        }
    } else {
        for (n, (tool, args)) in calls.iter().enumerate() {
            steps.push(json!({"op":"call","as":format!("s{n}"),"tool":tool,"args":args}))
        }
        match task {
            "read" => json!({"$":"s0","path":"/text"}),
            "filter" => {
                json!({"$":"s0","pipe":[{"op":"suffix","key":"path","suffix":".rs"},{"op":"project","key":"path"},{"op":"unique"}]})
            }
            _ => json!({"$":"s1"}),
        }
    };
    json!({"language":"structured","workflow_id":task,"steps":steps,"output":output})
}
async fn service(name: &str, args: &Value) -> Value {
    if name == "endpoint" {
        let index = args["index"].as_u64().unwrap();
        assert!((1..=3).contains(&index));
        tokio::time::sleep(Duration::from_millis(4 - index)).await;
    }
    match name {
        "sample"=>json!({"text":"bounded"}),
        "records"=>Value::Array((0..240).map(|n|json!({"path":(["lib.rs","main.rs","notes.md"][n%3]),"line":n,"text":"large local record".repeat(4)})).collect()),
        "endpoint"=>json!({"number":args["index"]}),
        "update" if args["allowed"]==true=>json!({"approved":true}),
        _=>panic!("illegal service dispatch")
    }
}
#[derive(Default)]
struct Counts {
    requests: usize,
    input: u64,
    output: u64,
    uploaded: usize,
    returned: usize,
    reads: usize,
    writes: usize,
    blocked: usize,
    max_parallel: usize,
    operations: u64,
    worker_us: u64,
}
impl Counts {
    fn accept(&mut self, tool: &str, value: &Value) {
        if tool == "update" {
            self.writes += 1
        } else {
            self.reads += 1
        }
        self.returned += encode(value).unwrap().len();
    }
}
fn issue(
    session: &mut Session<Memory>,
    schemas: &BTreeMap<String, Value>,
    spec: Option<(&str, Value)>,
    counts: &mut Counts,
) {
    let mut profile = Profile::preset(
        Preset::Coding,
        "https://fixture.invalid/chat".into(),
        "scripted".into(),
    );
    profile.stream = false;
    profile.credential = None;
    let plan = Preparation {
        privacy: &Privacy::default(),
        schemas,
        grant_generation: 1,
        now: 0,
        credential_version: None,
    }
    .prepare(&profile, session.request().unwrap())
    .unwrap();
    counts.requests += 1;
    counts.uploaded += plan.payload().len();
    counts.input += plan.manifest().estimated_input_tokens;
    let reply = if let Some((name, args)) = spec {
        json!({"choices":[{"message":{"role":"assistant","tool_calls":[{"type":"function","id":format!("step-{}",counts.requests),
            "function":{"name":name,"arguments":args.to_string()}}]},"finish_reason":"tool_calls"}]})
    } else {
        json!({"choices":[{"message":{"role":"assistant","content":"Outcome received"},"finish_reason":"stop"}]})
    };
    let mut decoder = Decoder::for_plan(&plan, Privacy::default());
    let bytes = encode(&reply).unwrap();
    counts.output += (bytes.len() as u64).div_ceil(3);
    decoder.feed(&bytes).unwrap();
    let attempt = session.dispatch(Clock::default()).unwrap();
    for frame in decoder.finish().unwrap().frames {
        session.receive(&attempt, frame, Clock::default()).unwrap()
    }
}
async fn scheduled(
    worker: &mut Worker,
    permit: &antigem_engine::Permit,
    counts: &mut Counts,
) -> flow::ResultData {
    let mut steps = Steps::start(permit, 30, 60000, Clock::default()).unwrap();
    let live = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    loop {
        match worker.next().await.unwrap() {
            WorkerEvent::Batch(batch) => {
                let mut responses = vec![];
                let mut jobs = tokio::task::JoinSet::new();
                for op in &batch.operations {
                    let review = steps
                        .inspect(op.number, &op.call, &mut Registry, Clock::default())
                        .unwrap();
                    let choice = matches!(review.review(), Review::Confirm(_))
                        .then(|| review.decision().clone());
                    if review
                        .authorize(
                            &actor(),
                            choice.as_ref().map(|id| (id, true)),
                            Clock::default(),
                        )
                        .is_err()
                    {
                        counts.blocked += 1;
                        responses.push(Response {
                            number: op.number,
                            status: Status::Blocked,
                            data: Value::Null,
                        });
                        continue;
                    }
                    let (name, args, n) =
                        (op.call.name.clone(), op.call.arguments.clone(), op.number);
                    let (live, peak) = (live.clone(), peak.clone());
                    jobs.spawn(async move {
                        let active = live.fetch_add(1, Ordering::AcqRel) + 1;
                        peak.fetch_max(active, Ordering::AcqRel);
                        let value = service(&name, &args).await;
                        live.fetch_sub(1, Ordering::AcqRel);
                        (
                            name,
                            Response {
                                number: n,
                                status: Status::Success,
                                data: value,
                            },
                        )
                    });
                }
                while let Some(job) = jobs.join_next().await {
                    let (name, response) = job.unwrap();
                    counts.accept(&name, &response.data);
                    responses.push(response)
                }
                responses.sort_by_key(|v| v.number);
                batch.respond(responses, Duration::ZERO).unwrap();
            }
            WorkerEvent::Finished(outcome) => {
                counts.max_parallel = peak.load(Ordering::Acquire);
                counts.operations = outcome.metrics.operations;
                counts.worker_us = outcome.metrics.active_us;
                return outcome;
            }
        }
    }
}
async fn trial(task: &str, mode: Mode, lang: Language) -> Check<Value> {
    let start = Instant::now();
    let (mut policy, options) = options(
        if mode == Mode::Native {
            Mode::Hybrid
        } else {
            mode
        },
        Limits::default(),
    );
    policy.languages = BTreeSet::from([match lang {
        Language::Structured => "structured",
        Language::Rhai => "rhai",
    }
    .into()]);
    let options = policy
        .resolve(&Budget::process(), options.registry())
        .unwrap();
    let mut schemas = options
        .registry()
        .keys()
        .map(|name| {
            (
                name.clone(),
                json!({"name":name,"parameters":{"type":"object"}}),
            )
        })
        .collect::<BTreeMap<_, _>>();
    if mode != Mode::Native {
        policy.project(&mut schemas, &options).unwrap()
    }
    let mut session = Session::new(
        Memory::new(1, 4 << 20),
        binding(),
        actor(),
        schemas.keys().cloned().collect(),
        8,
    )
    .unwrap();
    let run = submit(
        &mut session,
        Action::Send {
            profile_revision: 1,
            text: format!("Complete synthetic workload {task}."),
        },
    )
    .run_id;
    let now = Clock::default();
    let (plan, expected, _) = fixture(task);
    let mut counters = Counts::default();
    let direct = mode == Mode::Native || mode == Mode::Hybrid && task == "read";
    let result = if direct {
        let mut returns = vec![];
        for spec in plan {
            issue(&mut session, &schemas, Some(spec), &mut counters);
            let call = session.proposed().unwrap().clone();
            session.review(&mut Registry, now).unwrap();
            if session.state() == State::Ready {
                counters.blocked += 1;
                continue;
            }
            if matches!(session.state(), State::Waiting(_)) {
                approve(&mut session, &run)
            }
            let permit = session.begin(now).unwrap();
            let value = service(&call.name, &call.arguments).await;
            counters.accept(&call.name, &value);
            counters.max_parallel = 1;
            session
                .finish(permit, Status::Success, value.to_string(), None, now)
                .unwrap();
            returns.push(value)
        }
        // Independent scripted model oracle for the direct-call baseline.
        match task {
            "read" => returns[0]["text"].clone(),
            "filter" => {
                let mut paths = vec![];
                for row in returns[0].as_array().unwrap() {
                    let name = row["path"].as_str().unwrap();
                    if name.ends_with(".rs") && !paths.contains(&name) {
                        paths.push(name)
                    }
                }
                json!(paths)
            }
            "parallel" => json!(
                returns
                    .iter()
                    .map(|r| r["number"].as_i64().unwrap())
                    .sum::<i64>()
            ),
            "contradiction" => {
                assert_ne!(returns[0], returns[1]);
                Value::Null
            }
            _ => Value::Null,
        }
    } else {
        issue(
            &mut session,
            &schemas,
            Some(("execute_workflow", program(task, lang))),
            &mut counters,
        );
        let job = options
            .prepare(&session.proposed().unwrap().arguments, &Privacy::default())
            .unwrap();
        session.review(&mut Registry, now).unwrap();
        approve(&mut session, &run);
        let permit = session.begin(now).unwrap();
        let mut worker = Worker::spawn(
            job,
            &session.store().budget(),
            &binding().session_id,
            Privacy::default(),
        )
        .unwrap();
        let data = scheduled(&mut worker, &permit, &mut counters).await;
        assert_eq!(
            data.error,
            match task {
                "contradiction" => Some(Error::RequestConflict),
                "denial" => Some(Error::Denied),
                _ => None,
            }
        );
        if task == "parallel" {
            assert_eq!(counters.max_parallel, 3)
        }
        session
            .finish(
                permit,
                data.status(),
                json!({"result":data.output,"status":data.status()}).to_string(),
                None,
                now,
            )
            .unwrap();
        data.output.unwrap_or(Value::Null)
    };
    if result != expected
        || counters.writes != usize::from(task == "denial")
        || counters.blocked != usize::from(task == "denial")
    {
        return Err("corpus outcome or approved effect mismatch".into());
    }
    issue(&mut session, &schemas, None, &mut counters);
    assert_eq!(session.state(), State::Finished);
    let price = Price {
        version: 1,
        currency: "USD".into(),
        input: 1_000_000,
        output: 2_000_000,
        cached: None,
        cache_write: None,
    };
    let cost = price
        .micros(Units {
            input: counters.input,
            output: counters.output,
            ..Default::default()
        })
        .unwrap();
    Ok(
        json!({"task":task,"mode":mode,"language":if mode==Mode::Native{None}else{Some(lang)},"direct":direct,"modelRequests":counters.requests,
        "localResultBytes":counters.returned,"modelRequestBytes":counters.uploaded,"estimatedInput":counters.input,"estimatedOutput":counters.output,
        "workerUs":counters.worker_us,"operations":counters.operations,"reads":counters.reads,"writes":counters.writes,"blocked":counters.blocked,
        "concurrent":counters.max_parallel,"simulatedMicros":cost,"elapsedUs":start.elapsed().as_micros() as u64,"retries":0}),
    )
}
pub(super) async fn run(o: &mut Observed) -> Check {
    let mut report = vec![];
    for task in TASKS {
        let baseline = trial(task, Mode::Native, Language::Structured).await?;
        for mode in [Mode::Code, Mode::Hybrid] {
            for lang in [Language::Structured, Language::Rhai] {
                let row = trial(task, mode, lang).await?;
                if task == "filter" {
                    o.check(
                        row["modelRequestBytes"].as_u64() < baseline["modelRequestBytes"].as_u64(),
                        "local projection moves fewer bytes",
                    )?
                }
                o.check(
                    row["writes"] == baseline["writes"]
                        && row["reads"] == baseline["reads"]
                        && row["blocked"] == baseline["blocked"],
                    "approved effects and exact semantic output match",
                )?;
                report.push(row);
            }
        }
        report.push(baseline);
    }
    for row in &report {
        o.writes += row["writes"].as_u64().unwrap() as usize;
        o.reads += row["reads"].as_u64().unwrap() as usize;
        o.requests += row["modelRequests"].as_u64().unwrap() as usize;
        o.simulated_charges += row["simulatedMicros"].as_u64().unwrap();
    }
    o.metrics = json!({"trials":report,"actualSpend":null,"simulated":true});
    Ok(())
}
