mod jobs;
pub(super) fn helper(args: &[String]) -> Check {
    jobs::helper(args)
}
use super::*;
use antigem_contract::*;
use antigem_engine::Call;
use antigem_native::policy::Action;
use antigem_native::policy::*;
use antigem_providers::privacy::Privacy;
use std::{collections::BTreeMap, path::Path};

fn principal() -> Principal {
    let raw: Value = serde_json::from_str(include_str!("../../../examples/replay.json")).unwrap();
    Principal::local(
        ActorId::new("operator").unwrap(),
        serde_json::from_value(raw["binding"].clone()).unwrap(),
    )
}
fn call(tool: &str, args: Value) -> Call {
    Call {
        id: CallId::new("proposal").unwrap(),
        name: tool.into(),
        arguments: args,
    }
}
fn process(args: Value) -> Call {
    call("run_process", json!({"program":"approved","args":args}))
}
fn gate() -> Policy {
    let program = Program {
        executable: "/test/benign".into(),
        sha256: "a".repeat(64),
        arguments: vec![
            vec!["check".into()],
            vec!["version".into()],
            vec!["check".into(), "--force".into()],
            vec!["".into()],
        ],
        environment: BTreeMap::new(),
        isolation: Isolation::Required,
        read_only: true,
    };
    Policy {
        programs: BTreeMap::from([("approved".into(), program)]),
        approval_ms: 10,
        ..Default::default()
    }
}
fn hook(id: &str, action: Action) -> Hook {
    Hook {
        id: RequestId::new(id).unwrap(),
        event: Trigger::BeforeCommand,
        priority: 1,
        when: Selector::default(),
        action,
        optional: false,
    }
}
fn recording(o: &mut Observed) -> Check {
    let who = principal();
    let mut privacy = Privacy::default();
    privacy.register("split-private-canary".into()).unwrap();
    let caps = Capabilities {
        process: true,
        sandbox: true,
        git: true,
    };
    let mut base = gate();
    base.hooks.push(hook("seen", Action::Observe));
    let mut policy = Gate::new(base.clone(), privacy.clone(), caps).unwrap();
    let mut recorder = Vec::new();
    let mut invalid = vec![
        process(json!([""])),
        process(json!(["check", "--force"])),
        process(json!(["check", "&&", "other"])),
        process(json!(["check; other"])),
        process(json!(["../escape"])),
        process(json!(["/"])),
        process(json!(["$UNDEFINED"])),
        process(json!(["check", "--exec"])),
        process(json!(["split-private-canary"])),
        call(
            "run_process",
            json!({"program":"approved","args":["check"],"environment":["TOKEN"]}),
        ),
        call(
            "run_process",
            json!({"program":"approved","args":["check"],"cwd":"/"}),
        ),
        call(
            "run_process",
            json!({"program":"approved","args":["check"],"timeout_ms":0}),
        ),
        call("git", json!({"operation":"push"})),
        call("shell", json!({"command":"rm \"\""})),
        call("run_process", json!({"program":"rm","args":["-rf","/"]})),
        call("read_file", json!({"path":".env"})),
        call("pty", json!({})),
        call("external_hook", json!({})),
        call("fetch", json!({"url":"https://unapproved.invalid"})),
    ];
    for name in ["unknown", "workflow", "delegate", "legacy-shell"] {
        invalid.push(call(name, json!({})));
    }
    for proposal in &invalid {
        if let Ok(plan) = policy.review(&who, proposal, 0) {
            if let Ok(actual) = policy.authorize(plan, &who, proposal, true, 1) {
                recorder.push(actual)
            }
        }
        if !policy.log().back().unwrap().hooks.is_empty() {
            return Err("hard denial reached hook".into());
        }
    }
    o.check(
        recorder.is_empty(),
        "denials reached neither hook nor executor",
    )?;
    let cmd = process(json!(["check"]));
    for change in 0..6 {
        let mut review = Gate::new(base.clone(), privacy.clone(), caps).unwrap();
        let plan = review.review(&who, &cmd, 0).unwrap();
        let mut current = who.clone();
        let mut final_call = cmd.clone();
        match change {
            0 => current.binding.owner_generation += 1,
            1 => current.actor = ActorId::new("model").unwrap(),
            2 => review.revoke(),
            3 => final_call = process(json!(["version"])),
            _ => {}
        }
        if let Ok(actual) = review.authorize(
            plan,
            &current,
            &final_call,
            change != 4,
            if change == 5 { 10 } else { 1 },
        ) {
            recorder.push(actual);
        }
    }
    o.check(
        recorder.is_empty(),
        "stale authority, changed arguments, cancellation and expiry cannot dispatch",
    )?;
    let mut missing = Gate::new(
        base.clone(),
        privacy.clone(),
        Capabilities {
            process: true,
            ..Default::default()
        },
    )
    .unwrap();
    o.check(
        missing.review(&who, &cmd, 0).is_err(),
        "no fallback when sandbox is missing",
    )?;
    for path in [
        "/bin/bash",
        "/bin/rm",
        "/usr/bin/env",
        "/usr/bin/python3",
        "/usr/bin/git",
    ] {
        let mut bad = base.clone();
        bad.programs.get_mut("approved").unwrap().executable = path.into();
        o.check(
            Gate::new(bad, privacy.clone(), caps).is_err(),
            "unmediated interpreter or destructive program refused",
        )?;
    }
    base.hooks.push(hook(
        "rewrite",
        Action::Replace {
            field: "args".into(),
            value: json!(["check", "--force"]),
        },
    ));
    let mut changed = Gate::new(base, privacy, caps).unwrap();
    o.check(
        changed.review(&who, &cmd, 0).is_err() && recorder.is_empty(),
        "dangerous rewrite denied",
    )?;
    let plan = policy.review(&who, &cmd, 0).unwrap();
    o.check(
        plan.decision() == Decision::Ask,
        "process always requires decision",
    )?;
    recorder.push(policy.authorize(plan, &who, &cmd, true, 1).unwrap());
    o.check(
        recorder == [cmd]
            && !json!(policy.log())
                .to_string()
                .contains("split-private-canary"),
        "single scoped dispatch, safe audit",
    )?;
    o.metrics = json!({"rejected":invalid.len()+6,"deniedDispatches":0,"recorded":recorder.len(),"processes":0});
    Ok(())
}
fn hooks(o: &mut Observed) -> Check {
    let who = principal();
    let caps = Capabilities {
        process: true,
        sandbox: true,
        git: true,
    };
    let mut config = gate();
    config.hooks.push(hook(
        "rewrite",
        Action::Replace {
            field: "args".into(),
            value: json!(["version"]),
        },
    ));
    config.rules.push(Rule {
        id: RequestId::new("allow-readonly").unwrap(),
        when: Selector {
            program: Some("approved".into()),
            ..Default::default()
        },
        decision: Decision::Allow,
        expires_ms: Some(50),
        max_uses: Some(1),
    });
    let cmd = process(json!(["check"]));
    let mut gate = Gate::new(config.clone(), Privacy::default(), caps).unwrap();
    let plan = gate.review(&who, &cmd, 1).unwrap();
    o.check(
        plan.decision() == Decision::Ask
            && plan.preview()["effective"]["arguments"]["args"] == json!(["version"]),
        "rewrite visible despite matching allow",
    )?;
    let actual = gate.authorize(plan, &who, &cmd, true, 2).unwrap();
    o.check(
        actual.arguments["args"] == json!(["version"]) && gate.review(&who, &cmd, 3).is_err(),
        "use count consumed for exact scope",
    )?;
    let mut timed = Gate::new(config.clone(), Privacy::default(), caps).unwrap();
    o.check(
        matches!(
            timed.review_until(&who, &cmd, 0, || 1001),
            Err(Error::Timeout)
        ),
        "hook budget fails closed",
    )?;
    let mut conflict = config.clone();
    conflict.hooks.push(hook(
        "rewrite2",
        Action::Replace {
            field: "args".into(),
            value: json!(["check"]),
        },
    ));
    o.check(
        Gate::new(conflict, Privacy::default(), caps)
            .unwrap()
            .review(&who, &cmd, 1)
            .is_err(),
        "multiple writes rejected",
    )?;
    config.rules.push(Rule {
        id: RequestId::new("deny").unwrap(),
        when: Selector {
            arguments: Some(vec!["version".into()]),
            ..Default::default()
        },
        decision: Decision::Deny,
        expires_ms: None,
        max_uses: None,
    });
    o.check(
        Gate::new(config.clone(), Privacy::default(), caps)
            .unwrap()
            .review(&who, &cmd, 0)
            .is_err(),
        "denial after rewrite",
    )?;
    config.hooks.push(Hook {
        event: Trigger::PostTool,
        ..hook(
            "mask",
            Action::Redact {
                literal: "synthetic-private".into(),
            },
        )
    });
    config.hooks.push(Hook {
        event: Trigger::Prepare,
        ..hook(
            "guide",
            Action::AppendInstruction {
                text: "run only approved actions".into(),
            },
        )
    });
    let filter = Gate::new(config, Privacy::default(), caps).unwrap();
    o.check(
        filter
            .filter(Trigger::PostTool, &who, &cmd, "synthetic-private")
            .unwrap()
            == "[redacted]"
            && filter
                .filter(Trigger::Prepare, &who, &cmd, "input")
                .unwrap()
                .ends_with("run only approved actions"),
        "filtered output and lifecycle advice",
    )?;
    Ok(())
}
pub(super) fn run(case: &Case, _root: &Path, o: &mut Observed) -> Check {
    match case.id.as_str() {
        "job-lifetime" => jobs::run(_root, o),
        "restore-checkpoint" => jobs::restore(_root, o),
        "recording-executor" => recording(o),
        "hook-policy" => hooks(o),
        _ => Err("missing policy mapping".into()),
    }
}
