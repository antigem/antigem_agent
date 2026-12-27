use crate::profile::print_json;
use antigem_contract::*;
use antigem_providers::catalog::*;
use std::{fs::File, io::Read};
fn read(path: &str) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    File::open(path)
        .map_err(|_| Error::Unavailable)?
        .take((2 << 20) + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Storage)?;
    if bytes.len() > 2 << 20 {
        return Err(Error::TooLarge);
    }
    Ok(bytes)
}
pub fn run(args: &[String]) -> Result<()> {
    match args {
        [op] if op == "plugins" => {
            print!("{PLUGINS}");
            Ok(())
        }
        [op] if op == "license" => {
            print!("{NOTICE}");
            Ok(())
        }
        [op, name] if op == "info" => print_json(&lookup(name)?),
        [op, text] if op == "search" => print_json(&search(text, 0, 20)?),
        [op, text, page] if op == "search" => print_json(&search(
            text,
            page.parse().map_err(|_| Error::InvalidMessage)?,
            20,
        )?),
        [op, name] if op == "models" => print_json(&built_in(name)?),
        [op, name, model, d] if op == "profile" => {
            print_json(&built_in(name)?.profile(model, dialect(d).ok_or(Error::Unsupported)?)?)
        }
        [op, private, file] if op == "inspect" => {
            print_json(&crate::database::open(private)?.inspect_catalog(&read(file)?)?)
        }
        [op, private, file, digest, old] if op == "install" => {
            let db = crate::database::open(private)?;
            db.install_catalog(
                &read(file)?,
                digest,
                old.parse().map_err(|_| Error::InvalidMessage)?,
            )
        }
        [op, private, source, old] if op == "rollback" => {
            print_json(&crate::database::open(private)?.rollback_catalog(
                &ProviderId::new(source)?,
                old.parse().map_err(|_| Error::InvalidMessage)?,
            )?)
        }
        [op, private, source, id] if op == "models" => print_json(
            &crate::database::open(private)?
                .provider(&ProviderId::new(source)?, &ProviderId::new(id)?)?,
        ),
        [op, private, source, id, model, d] if op == "profile" => print_json(
            &crate::database::open(private)?
                .provider(&ProviderId::new(source)?, &ProviderId::new(id)?)?
                .profile(model, dialect(d).ok_or(Error::Unsupported)?)?,
        ),
        _ => Err(Error::InvalidMessage),
    }
}
