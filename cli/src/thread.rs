//! Private, local operator commands. No prompt text in argv, provider I/O,
//! synthetic receipt inference or implicit consent.
use crate::{
    database::open,
    profile::{print_json, read},
};
use antigem_contract::*;
use antigem_providers::privacy::Privacy;
use antigem_store::portable::Native;
use std::io;

fn input<T: serde::de::DeserializeOwned>() -> Result<T> {
    decode(&read(io::stdin())?)
}
fn number(s: &str) -> Result<u64> {
    s.parse().map_err(|_| Error::InvalidMessage)
}
pub fn run(args: &[String]) -> Result<()> {
    let [path, args @ ..] = args else {
        return Err(Error::InvalidMessage);
    };
    let db = open(path)?;
    let actor = ActorId::new("operator")?;
    let privacy = Privacy::default();
    match args {
        [op] if op == "list" => return print_json(&db.threads(&actor, None)?),
        [op, after] if op == "list" => {
            return print_json(&db.threads(&actor, Some(&ThreadId::new(after)?))?);
        }
        [op] if op == "session" => {
            let binding: Binding = input()?;
            privacy.validate_json(
                &serde_json::to_value(&binding).map_err(|_| Error::InvalidMessage)?,
            )?;
            return print_json(db.create(&actor, binding)?.binding());
        }
        [op, id] if op == "create" => {
            let native: Native = input()?;
            return print_json(
                &db.create_thread(actor, ThreadId::new(id)?, native, privacy)?
                    .status()?,
            );
        }
        _ => {}
    }
    let [id, action @ ..] = args else {
        return Err(Error::InvalidMessage);
    };
    let thread = db.thread(actor, ThreadId::new(id)?, privacy)?;
    let nonce = |s: &str| RequestId::new(s);
    match action {
        [op] if op == "status" => return print_json(&thread.status()?),
        [op] if op == "routes" => return print_json(&thread.routes(None)?),
        [op, v] if op == "routes" => return print_json(&thread.routes(Some(&SessionId::new(v)?))?),
        [op, v] if op == "turns" => return print_json(&thread.turns(number(v)?)?),
        [op, v] if op == "moves" => return print_json(&thread.moves(number(v)?)?),
        [op, v] if op == "confirm" => return print_json(&thread.confirm(number(v)?, &input()?)?),
        [op] if op == "preview" => return print_json(&thread.preview(&input()?)?),
        [op, stamp] if op == "dispatch" => return print_json(&thread.dispatch(&input()?, stamp)?),
        [op] if op == "observe" => thread.observe(&input()?)?,
        [op, id] if op == "audit" => return print_json(&thread.audit(&nonce(id)?)?),
        [op, id] if op == "decline" => thread.decline(&nonce(id)?)?,
        [op, v, s] if op == "lost" => thread.lost(number(v)?, &SessionId::new(s)?)?,
        [op, v, s] if op == "refresh" => thread.refresh(number(v)?, &SessionId::new(s)?)?,
        [op, v] if op == "freeze" || op == "unfreeze" => {
            thread.freeze(number(v)?, op == "freeze")?
        }
        [op, yes] if op == "purge" && yes == "confirm" => {
            return print_json(&thread.purge_payloads()?);
        }
        [op, v, yes] if op == "unlink" && yes == "confirm" => return thread.unlink(number(v)?),
        _ => return Err(Error::InvalidMessage),
    }
    print_json(&thread.status()?)
}
