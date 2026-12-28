//! Protocol-only stdout. Credentials, roots and policy come from the host.
use antigem_acp::agent::{Agent, Config, Files};
use antigem_contract::{Error, Result};
use std::{path::Path, rc::Rc};
pub fn serve(args: &[String]) -> Result<()> {
    let [private, root, path] = args else {
        return Err(Error::InvalidMessage);
    };
    let db = crate::database::open(private)?;
    let config = Config::load(Path::new(path), Path::new(root))?;
    let host = Rc::new(Files(private.into()));
    let agent = Agent::new(config, root.into(), private.into(), db, host)?;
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
