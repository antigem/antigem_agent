//! Trusted local controls only. No raw peer input or listener.
use crate::{
    database::open,
    profile::{print_json, read},
};
use antigem_contract::*;
use antigem_providers::privacy::Privacy;
use antigem_store::hosts::{Authority, Completion, Registration, Service, matrix};
use serde_json::json;
pub fn run(args: &[String]) -> Result<()> {
    if args == ["matrix"] {
        return print_json(&matrix());
    }
    let [path, id, action @ ..] = args else {
        return Err(Error::InvalidMessage);
    };
    let config: Registration = decode(&read(std::io::stdin())?)?;
    let db = open(path)?;
    let store = db.attach(&ActorId::new("operator")?, &SessionId::new(id)?)?;
    if action == ["check"] {
        config.validate(store.binding())?;
        return print_json(&json!({"valid":true,"connected":false}));
    }
    let mut host = if action == ["register"] {
        Authority::open(store, config.clone(), Privacy::default())?
    } else {
        Authority::reopen(store, config.clone(), Privacy::default())?
    };
    match action {
        [op] if op == "status" || op == "register" => {}
        [op, yes] if op == "retire" && yes == "confirm" => return host.retire(),
        [op, name] if op == "disable" || op == "enable" => {
            let service: Service =
                serde_json::from_value(json!(name)).map_err(|_| Error::Unsupported)?;
            host.disable(service, op == "disable")?
        }
        [op, digest, result] if op == "resolve" => {
            let (origin, item) = host.outstanding()?.ok_or(Error::Unavailable)?;
            if item.digest != *digest {
                return Err(Error::StaleReply);
            }
            host.reconcile(
                &origin,
                &item,
                match result.as_str() {
                    "applied" => Completion::Applied,
                    "rejected" => Completion::Rejected,
                    "stopped" => Completion::ConfirmedStopped,
                    _ => return Err(Error::InvalidMessage),
                },
            )?
        }
        _ => return Err(Error::InvalidMessage),
    }
    let enabled = config
        .enabled
        .into_iter()
        .filter(|s| host.enabled(*s))
        .collect::<Vec<_>>();
    print_json(
        &json!({"target":host.endpoint(),"enabled":enabled,"outstanding":host.outstanding()?.map(|(_,r)|r),"connected":false}),
    )
}
