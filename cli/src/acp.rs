//! Protocol-only stdout. Credentials, roots and policy come from the host.
use antigem_acp::agent::{Agent, Config, Files};
use antigem_contract::{Error, Result};
use std::{path::Path, rc::Rc};
fn host(args: &[String]) -> Result<Rc<Agent>> {
    let [private, root, path] = args else {
        return Err(Error::InvalidMessage);
    };
    let db = crate::database::open(private)?;
    let config = Config::load(Path::new(path), Path::new(root))?;
    let host = Rc::new(Files(private.into()));
    Agent::new(config, root.into(), private.into(), db, host)
}

pub fn recover(args: &[String]) -> Result<()> {
    use antigem_contract::SessionId;
    use antigem_store::Resolution;
    let [_, _, _, id, op, rest @ ..] = args else {
        return Err(Error::InvalidMessage);
    };
    let action = match (op.as_str(), rest) {
        ("inspect" | "export", []) => None,
        ("resolve", [cursor, answer]) => Some((
            cursor.parse::<u64>().map_err(|_| Error::InvalidMessage)?,
            match answer.as_str() {
                "applied" => Resolution::ObservedApplied,
                "not-applied" => Resolution::ObservedNotApplied,
                "abandon" => Resolution::AbandonWithoutReplay,
                _ => return Err(Error::InvalidMessage),
            },
        )),
        _ => return Err(Error::InvalidMessage),
    };
    let agent = host(&args[..3])?;
    let editor = agent.recover(&SessionId::new(id)?)?;
    let store = editor.store();
    if let Some((cursor, decision)) = action {
        if store.summary()?.cursor != cursor {
            return Err(Error::StaleReply);
        }
        return store.acknowledge(decision);
    }
    if op == "export" {
        return store.export(std::io::stdout().lock());
    }
    crate::profile::print_json(&store.summary()?)
}

pub fn serve(args: &[String]) -> Result<()> {
    let agent = host(args)?;
    let rt = crate::live::runtime()?;
    let result = tokio::task::LocalSet::new().block_on(&rt, async {
        agent
            .connection(tokio::io::stdin(), tokio::io::stdout())?
            .join()
            .await
    });
    rt.shutdown_timeout(std::time::Duration::from_secs(2));
    result
}
