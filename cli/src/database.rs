use crate::profile::print_json;
use antigem_contract::*;
use antigem_engine::{SessionStore, budget::*};
use antigem_store::*;
use serde_json::{Value, json};
use std::{io, path::Path, time::SystemTime};

pub fn open(path: &str) -> Result<Database> {
    let root = Path::new(path);
    if root
        .symlink_metadata()
        .map_err(|_| Error::Unavailable)?
        .is_symlink()
    {
        return Err(Error::Denied);
    }
    Database::open(root, Budget::process())
}
pub fn resources(args: &[String]) -> Result<()> {
    let Some((path, action)) = args.split_first() else {
        return Err(Error::InvalidMessage);
    };
    let db = open(path)?;
    let mut settings = db.settings()?;
    match action {
        [] => {}
        [op] if op == "show" => {}
        [op, name] if op == "preset" => {
            settings = Settings {
                preset: serde_json::from_value(Value::String(name.clone()))
                    .map_err(|_| Error::InvalidMessage)?,
                ..Default::default()
            };
        }
        [op, pointer, value] if op == "set" => {
            settings = settings.edit(
                pointer,
                Some(serde_json::from_str(value).map_err(|_| Error::InvalidMessage)?),
            )?;
        }
        [op] if op == "reset" => settings = Settings::default(),
        [op, pointer] if op == "reset" => settings = settings.edit(pointer, None)?,
        _ => return Err(Error::InvalidMessage),
    }
    if !action.is_empty() && action[0] != "show" {
        db.save_settings(&settings)?;
    }
    let policy = settings.resolve()?;
    let pool = db.budget();
    pool.sample();
    let ranges = RANGES
        .iter()
        .map(|(k, min, max)| json!([format!("/resources{k}"), min, max]))
        .collect::<Vec<_>>();
    print_json(
        &json!({"resources":policy,"user_settings":settings,"limits_in_key_units":ranges,
        "current_process":pool.stats(),"disk_bytes":db.disk_bytes()?,"warning":if policy.budget_mib>64{Some("Above Balanced. Actual resident memory also includes the allocator and libraries.")}else{None::<&str>}}),
    )
}
pub fn sessions(args: &[String]) -> Result<()> {
    let Some((path, action)) = args.split_first() else {
        return Err(Error::InvalidMessage);
    };
    let db = open(path)?;
    let actor = ActorId::new("operator")?;
    let attach = |id: &str| db.attach(&actor, &SessionId::new(id)?);
    match action {
        [op] if op == "list" => print_json(&db.list(&actor, None, 50)?),
        [op, id] if op == "list" => print_json(&db.list(&actor, Some(&SessionId::new(id)?), 50)?),
        [op, id] if op == "inspect" => {
            let s = attach(id)?;
            let info = s.summary()?;
            let mut attempts = vec![];
            if let Some(run) = &info.active_run {
                for step in 1..=128 {
                    let Some(attempt) = s.attempt(run, step)? else {
                        break;
                    };
                    attempts.push(attempt);
                }
            }
            print_json(
                &json!({"session":info,"active_requests":attempts,"messages":s.message_count()?}),
            )
        }
        [op, id] if op == "history" => {
            print_json(&attach(id)?.window(Direction::Before, None, 50)?)
        }
        [op, id, dir, cursor] if op == "history" => {
            let direction = match dir.as_str() {
                "before" => Direction::Before,
                "after" => Direction::After,
                _ => return Err(Error::InvalidMessage),
            };
            print_json(&attach(id)?.window(
                direction,
                Some(cursor.parse().map_err(|_| Error::InvalidMessage)?),
                50,
            )?)
        }
        [op, id, seq] if op == "event" => {
            print_json(&attach(id)?.event(seq.parse().map_err(|_| Error::InvalidMessage)?)?)
        }
        [op, id, after] if op == "events" => {
            let s = attach(id)?;
            print_json(&s.page(PageRequest {
                owner_generation: s.binding().owner_generation,
                after: after.parse().map_err(|_| Error::InvalidMessage)?,
                limit: MAX_PAGE,
            })?)
        }
        [op, id, after] if op == "traces" => {
            print_json(&attach(id)?.traces(after.parse().map_err(|_| Error::InvalidMessage)?)?)
        }
        [op, id] if op == "purge-traces" => print_json(&attach(id)?.purge_traces()?),
        #[cfg(all(feature = "jobs", target_os = "linux"))]
        [op, id, job] if op == "job" => print_json(&antigem_native::workspace::job_receipt(
            Path::new(path),
            &actor,
            attach(id)?.binding(),
            &RequestId::new(job)?,
        )?),
        [op, id, key] if op == "workflow" => {
            print_json(&attach(id)?.workflow(&RequestId::new(key)?)?)
        }
        [op, id] if op == "transcript" => attach(id)?.transcript(
            io::stdout().lock(),
            &antigem_providers::privacy::Privacy::default(),
        ),
        [op, id] if op == "export" => attach(id)?.export(io::stdout().lock()),
        [op, id] if op == "fork" => print_json(
            &attach(id)?
                .fork(
                    SessionId::new(random_id("session")?)?,
                    ThreadId::new(random_id("thread")?)?,
                )?
                .summary()?,
        ),
        [op, id, confirm] if op == "delete" && confirm == "confirm" => attach(id)?.delete(),
        [op, id, answer] if op == "resolve" => attach(id)?.acknowledge(match answer.as_str() {
            "applied" => Resolution::ObservedApplied,
            "not-applied" => Resolution::ObservedNotApplied,
            "abandon" => Resolution::AbandonWithoutReplay,
            _ => return Err(Error::InvalidMessage),
        }),
        [op] if op == "collect" => {
            print_json(&json!({"removed_bytes":db.collect(SystemTime::now())?}))
        }
        [op] if op == "check" => db.integrity(),
        _ => Err(Error::InvalidMessage),
    }
}
