use antigem_contract::*;
use antigem_engine::Request;
use antigem_providers::{chat::Decoder, plan::*, privacy::Privacy};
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
pub fn prepare(p: &Profile, r: &Request, privacy: &Privacy, now: u64) -> Result<Plan> {
    Preparation {
        privacy,
        schemas: &Default::default(),
        grant_generation: 1,
        now,
        credential_version: p.credential.as_ref().map(|_| 1),
    }
    .prepare(p, r)
}
pub fn command(args: &[String]) -> Result<()> {
    match (args[0].as_str(), &args[1..]) {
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
        ("set", [path, pointer, value]) => {
            let profile = load(path)?;
            if matches!(pointer.as_str(), "" | "/revision" | "/id" | "/credential")
                && !(pointer == "/credential" && value == "null")
            {
                return Err(Error::Denied);
            }
            let mut v = serde_json::to_value(&profile).unwrap();
            *v.pointer_mut(pointer).ok_or(Error::InvalidMessage)? =
                serde_json::from_str::<Value>(value).map_err(|_| Error::InvalidMessage)?;
            Privacy::default().validate_json(&v)?;
            let mut edited: Profile =
                serde_json::from_value(v).map_err(|_| Error::InvalidMessage)?;
            if edited.endpoint != profile.endpoint
                || edited.account != profile.account
                || edited.provider != profile.provider
            {
                edited.credential = Some(CredentialId::new("prompt")?);
            }
            let next = profile.revise(|p| *p = edited)?;
            print_json(&next)
        }
        ("preview", [path]) => {
            let p = load(path)?;
            let text = String::from_utf8(read(io::stdin())?).map_err(|_| Error::InvalidMessage)?;
            print_json(&prepare(&p, &request(&p, text), &Privacy::default(), 0)?)
        }
        ("decode", [path]) => {
            let p = load(path)?;
            let mut decoder = Decoder::new(p.stream, p.max_response_bytes, Privacy::default());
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
            for frame in decoder.finish()?.frames {
                print_json(&frame)?
            }
            Ok(())
        }
        _ => Err(Error::InvalidMessage),
    }
}
