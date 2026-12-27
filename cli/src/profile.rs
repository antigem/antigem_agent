use antigem_contract::*;
use antigem_engine::Request;
use antigem_providers::{plan::*, privacy::Privacy, wire::decode::Decoder};
use serde_json::Value;
use std::io::{self, Read};

pub fn read(reader: impl Read) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_MESSAGE as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Unavailable)?;
    if bytes.len() > MAX_MESSAGE {
        return Err(Error::TooLarge);
    }
    Ok(bytes)
}
pub fn load(path: &str) -> Result<Profile> {
    let raw = read(std::fs::File::open(path).map_err(|_| Error::Unavailable)?)?;
    let p = decode::<Profile>(&raw)?;
    p.validate()?;
    Ok(p)
}
pub fn print_json(value: &impl serde::Serialize) -> Result<()> {
    let mut out = std::io::stdout().lock();
    serde_json::to_writer_pretty(&mut out, value).map_err(|_| Error::Unavailable)?;
    std::io::Write::write_all(&mut out, b"\n").map_err(|_| Error::Unavailable)?;
    Ok(())
}
pub fn request(p: &Profile, text: String) -> Request {
    Request {
        text,
        profile_revision: p.revision,
        tools: vec![],
        pairs: vec![],
    }
}
pub fn prepare_once(
    p: &Profile,
    r: &Request,
    privacy: &Privacy,
    now: u64,
    once: Option<&str>,
) -> Result<Plan> {
    let rule = once
        .map(|s| serde_json::from_str(s).map_err(|_| Error::InvalidMessage))
        .transpose()?;
    Preparation {
        privacy,
        schemas: &Default::default(),
        grant_generation: 1,
        now,
        credential_version: p.credential.as_ref().map(|_| 1),
    }
    .with_options(
        p,
        r,
        &antigem_engine::budget::Budget::process(),
        None,
        rule.as_ref(),
        None,
    )
}
fn editable(p: &Profile) -> Value {
    let mut value = serde_json::to_value(p).unwrap();
    value["route"] = serde_json::json!(p.route);
    // Preserve old profile fingerprints while making both opt-ins editable.
    value["route"]["client_search"] = Value::Bool(p.route.client_search);
    value["route"]["cache_system"] = Value::Bool(p.route.cache_system);
    value
}
fn update(p: &Profile, v: Value) -> Result<()> {
    Privacy::default().validate_json(&v)?;
    let mut edited: Profile = serde_json::from_value(v).map_err(|_| Error::InvalidMessage)?;
    if edited.id != p.id
        || edited.revision != p.revision
        || edited
            .credential
            .as_ref()
            .is_some_and(|h| h.as_str() != "prompt" && Some(h) != p.credential.as_ref())
    {
        return Err(Error::Denied);
    }
    if edited.route.build_url(&edited)? != p.route.build_url(p)?
        || edited.account != p.account
        || edited.provider != p.provider
        || edited.route.auth != p.route.auth
        || edited.route.dialect != p.route.dialect
        || edited.route.operation != p.route.operation
    {
        edited.credential = Some(CredentialId::new("prompt")?);
    }
    let next = p.revise(|p| *p = edited)?;
    print_json(&next)
}
pub fn command(args: &[String]) -> Result<()> {
    match (args[0].as_str(), &args[1..]) {
        ("profile-export", [path]) | ("profile-copy", [path, _]) => {
            let mut p = load(path)?;
            if let Some(id) = args.get(2) {
                p.id = ProfileId::new(id)?;
                p.revision = 1;
            }
            p.route.preview_only = true;
            p.credential = None;
            p.headers.clear();
            p.route.headers.clear();
            p.route.private_network = false;
            Privacy::default()
                .validate_json(&serde_json::to_value(&p).map_err(|_| Error::InvalidMessage)?)?;
            print_json(&p)
        }
        ("profile-restore", [path, older]) => {
            let current = load(path)?;
            let prior = load(older)?;
            if current.id != prior.id || prior.revision >= current.revision {
                return Err(Error::RevisionConflict);
            }
            let restored = current.revise(|p| {
                *p = prior;
                p.credential = None;
                p.route.preview_only = true;
            })?;
            Privacy::default().validate_json(
                &serde_json::to_value(&restored).map_err(|_| Error::InvalidMessage)?,
            )?;
            print_json(&restored)
        }
        ("profile", [preset, url, model]) => {
            let preset = match preset.as_str() {
                "blank" => Preset::Blank,
                "coding" => Preset::Coding,
                "review" => Preset::Review,
                _ => return Err(Error::InvalidMessage),
            };
            let p = Profile::preset(preset, url.clone(), model.clone());
            p.validate()?;
            Privacy::default().validate_json(&serde_json::to_value(&p).unwrap())?;
            print_json(&p)
        }
        ("capabilities", [path]) => {
            let p = load(path)?;
            let (effective, origins) = antigem_providers::editor::resolve(&p, None)?;
            print_json(
                &serde_json::json!({"capabilities":p.route.dialect.caps(),"endpoint":p.route.build_url(&p)?,"effective":effective,"origins":origins,"maximum_attempts":effective.max_attempts(),"live":"unverified"}),
            )
        }
        ("edit", [path]) => {
            let p = load(path)?;
            let patches: Vec<antigem_providers::editor::Patch> = decode(&read(io::stdin())?)?;
            if patches.len() > 64 {
                return Err(Error::TooLarge);
            }
            let mut v = editable(&p);
            for patch in patches {
                patch.apply(&mut v)?;
            }
            update(&p, v)
        }
        ("compare", [a, b]) => {
            let a = read(std::fs::File::open(a).map_err(|_| Error::Unavailable)?)?;
            let b = read(std::fs::File::open(b).map_err(|_| Error::Unavailable)?)?;
            print_json(&antigem_providers::editor::compare(
                &a,
                &b,
                &Privacy::default(),
            )?)
        }
        ("recovery", [path, preset]) => {
            let p = load(path)?;
            let preset: antigem_providers::editor::RecoveryPreset =
                serde_json::from_value(Value::String(preset.clone()))
                    .map_err(|_| Error::InvalidMessage)?;
            let next = p.revise(|p| p.recovery = preset.policy())?;
            Privacy::default()
                .validate_json(&serde_json::to_value(&next).map_err(|_| Error::InvalidMessage)?)?;
            print_json(&next)
        }
        ("set", [path, pointer, value]) => {
            let profile = load(path)?;
            if matches!(pointer.as_str(), "" | "/revision" | "/id" | "/credential")
                && !(pointer == "/credential" && value == "null")
            {
                return Err(Error::Denied);
            }
            let mut v = editable(&profile);
            *v.pointer_mut(pointer).ok_or(Error::InvalidMessage)? =
                serde_json::from_str::<Value>(value).map_err(|_| Error::InvalidMessage)?;
            update(&profile, v)
        }
        ("preview", [path, ..]) if args.len() <= 3 => {
            let p = load(path)?;
            let text = String::from_utf8(read(io::stdin())?).map_err(|_| Error::InvalidMessage)?;
            print_json(&prepare_once(
                &p,
                &request(&p, text),
                &Privacy::default(),
                0,
                args.get(2).map(String::as_str),
            )?)
        }
        ("decode", [path]) => {
            let p = load(path)?;
            let mut decoder =
                Decoder::for_profile(&p, p.credential.as_ref().map(|_| 1), Privacy::default())?;
            let mut buf = [0; 4096];
            loop {
                let n = io::stdin().read(&mut buf).map_err(|_| Error::Unavailable)?;
                if n == 0 {
                    break;
                }
                for frame in decoder.feed(&buf[..n])?.frames {
                    print_json(&frame)?
                }
            }
            let result = decoder.finish_with_details()?;
            if let Some(v) = result.embedding {
                print_json(&v)?;
            }
            if let Some(usage) = result.usage {
                eprintln!("Reported units {usage:?}");
            }
            for frame in result.batch.frames {
                print_json(&frame)?
            }
            Ok(())
        }
        _ => Err(Error::InvalidMessage),
    }
}
