//! Owner-only context controls. Memory bodies and policy edits use bounded
//! standard input, keeping private authoring text out of command arguments.
use crate::profile::{print_json, read};
use antigem_contract::*;
use antigem_providers::privacy::Privacy;
use antigem_store::{context::*, knowledge::*};
use serde_json::json;
use std::{
    io,
    time::{SystemTime, UNIX_EPOCH},
};

fn n(s: &str) -> Result<u64> {
    s.parse().map_err(|_| Error::InvalidMessage)
}
fn time() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
pub fn run(args: &[String]) -> Result<()> {
    let [path, session, op, rest @ ..] = args else {
        return Err(Error::InvalidMessage);
    };
    let store = crate::database::open(path)?
        .attach(&ActorId::new("operator")?, &SessionId::new(session)?)?;
    store.refresh_expired_context(time())?;
    let guard = Privacy::default();
    let lib = store.library(&guard, time());
    let tail = rest.iter().map(String::as_str).collect::<Vec<_>>();
    let mut version = None;
    match (op.as_str(), tail.as_slice()) {
        ("settings", []) => {
            let (revision, policy) = store.context_policy()?;
            print_json(
                &json!({"revision":revision,"policy":policy,"host_opt_out":store.memory_disabled()?,"epoch":store.memory_epoch()?}),
            )?
        }
        ("configure", [revision]) => {
            let policy = decode::<ContextPolicy>(&read(io::stdin())?)?;
            version = Some(store.configure_context(n(revision)?, &policy, &guard)?)
        }
        ("disable-host", ["confirm"]) => store.disable_memory(true)?,
        ("enable-host", ["confirm"]) => store.disable_memory(false)?,
        ("add", [receipt]) | ("correct", [receipt, _]) => {
            let fact = decode::<Fact>(&read(io::stdin())?)?;
            let expected = tail.get(1).map(|v| n(v)).transpose()?.or(Some(0));
            print_json(&lib.propose(
                &RequestId::new(*receipt)?,
                Submitter::User,
                fact,
                expected,
            )?)?
        }
        ("review", []) | ("review", [_]) => print_json(
            &lib.pending(
                tail.first()
                    .map(|v| RequestId::new(*v))
                    .transpose()?
                    .as_ref(),
            )?,
        )?,
        ("approve" | "refuse" | "edit", [id]) => {
            let edit = if op == "edit" {
                Some(decode::<Fact>(&read(io::stdin())?)?)
            } else {
                None
            };
            print_json(&lib.decide(&RequestId::new(*id)?, op != "refuse", edit)?)?
        }
        ("show", [id]) => {
            let entry = lib.get(&RequestId::new(*id)?)?;
            print_json(&json!({"visible_text":entry.visible_text(),"entry":entry}))?
        }
        ("list", []) | ("search", [_]) | ("search", [_, _]) => {
            let origin = tail
                .get(1)
                .map(|s| {
                    serde_json::from_value::<Origin>(json!(s)).map_err(|_| Error::InvalidMessage)
                })
                .transpose()?;
            print_json(&lib.search(tail.first().copied().unwrap_or(""), origin, false)?)?
        }
        ("pin" | "unpin" | "expire" | "undo", [id, v]) | ("forget", [id, v, "confirm"]) => {
            let action = match op.as_str() {
                "pin" => Change::Pin(true),
                "unpin" => Change::Pin(false),
                "expire" => Change::Expire,
                "undo" => Change::Undo,
                _ => Change::Forget,
            };
            version = Some(lib.change(&RequestId::new(*id)?, n(v)?, action)?)
        }
        ("exclude" | "allow", [id, v, provider]) => {
            version = Some(lib.change(
                &RequestId::new(*id)?,
                n(v)?,
                Change::Exclude(ProviderId::new(*provider)?, op == "exclude"),
            )?)
        }
        ("merge", [id, v, src, source_revision, "confirm"]) => {
            let text = String::from_utf8(read(io::stdin())?).map_err(|_| Error::InvalidMessage)?;
            version = Some(lib.change(
                &RequestId::new(*id)?,
                n(v)?,
                Change::Merge {
                    from: RequestId::new(*src)?,
                    revision: n(source_revision)?,
                    text,
                },
            )?)
        }
        ("expire-due", []) => print_json(&lib.expire_due()?)?,
        ("extract-local", ["confirm"]) => print_json(&lib.extract_local(Conditions {
            on_power: true,
            network_allowed: true,
            privacy_allowed: true,
        })?)?,
        ("export", ["confirm"]) => {
            lib.export(io::stdout().lock())?;
        }
        ("snapshot", []) => print_json(&store.snapshot(Purpose::Main, true, u32::MAX, &guard)?)?,
        ("read-message", [position]) => print_json(&store.read_message(n(position)?, &guard)?)?,
        ("search-history" | "decisions" | "changed-files", [])
        | ("search-history" | "decisions" | "changed-files", [_])
        | ("search-history" | "decisions" | "changed-files", [_, _]) => {
            let lookup = match op.as_str() {
                "decisions" => Lookup::Decisions,
                "changed-files" => Lookup::ChangedFiles,
                _ => Lookup::Search,
            };
            print_json(&store.search_history(
                lookup,
                tail.first().copied().unwrap_or(""),
                tail.get(1).map(|v| n(v)).transpose()?,
                &guard,
            )?)?
        }
        ("compact", [through]) => print_json(&store.compact(n(through)?, &guard)?)?,
        ("summary", []) => print_json(&store.digest()?)?,
        ("clear-summary", ["confirm"]) => store.clear_digest()?,
        #[cfg(feature = "network")]
        ("summarize", [through, path]) => helper(&store, path, Some(n(through)?))?,
        #[cfg(feature = "network")]
        ("extract", [path]) => helper(&store, path, None)?,
        _ => return Err(Error::InvalidMessage),
    }
    if let Some(v) = version {
        print_json(&json!({"revision":v}))?
    }
    Ok(())
}
#[cfg(all(feature = "network", target_os = "linux"))]
pub fn on_power() -> bool {
    let Ok(sources) = std::fs::read_dir("/sys/class/power_supply") else {
        return false;
    };
    for power in sources {
        let Ok(item) = power else { return false };
        if std::fs::read_to_string(item.path().join("type")).is_ok_and(|s| s.trim() == "Battery")
            && !std::fs::read_to_string(item.path().join("status"))
                .is_ok_and(|s| matches!(s.trim(), "Charging" | "Full"))
        {
            return false;
        }
    }
    true
}

#[cfg(feature = "network")]
fn helper(store: &antigem_store::SqlStore, path: &str, through: Option<u64>) -> Result<()> {
    use crate::{live::*, profile::load};
    use antigem_engine::spend::Spend;
    use antigem_native::{
        helper::{Helper, isolated},
        http::Control,
    };
    use antigem_providers::editor::OperationKind;
    use tokio::sync::mpsc;
    let operation = if through.is_some() {
        OperationKind::Summary
    } else {
        OperationKind::Memory
    };
    let profile = isolated(&load(path)?, operation)?;
    if profile.route.price.is_none() || profile.route.cap_micros.is_none() {
        return Err(Error::Budget);
    }
    let (revision, policy) = store.context_policy()?;
    let epoch = store.memory_epoch()?;
    if through.is_some() && policy.summary == SummaryMode::Off
        || through.is_none()
            && (!policy.memory.extract
                || !policy.memory.model_writes()
                || profile.provider != store.binding().provider
                || profile.account != store.binding().account)
    {
        return Err(Error::Denied);
    }
    if profile.provider != store.binding().provider || profile.account != store.binding().account {
        store.allow_side_destination(&profile)?;
    }
    let (client, privacy) = connect(&profile)?;
    let mut extraction = None;
    let mut digest = None;
    let source = if let Some(through) = through {
        let original = store.digest_input(through, &privacy)?;
        let text = original.text.clone();
        print_json(&original.references)?;
        digest = Some(original);
        text
    } else {
        let library = store.library(&privacy, time());
        let job = library
            .claim(Conditions {
                on_power: true,
                network_allowed: true,
                privacy_allowed: true,
            })?
            .ok_or(Error::Unavailable)?;
        if job.records().is_empty() {
            library.settle(&job, &profile.model, &[])?;
            return Ok(());
        }
        let text = String::from_utf8(encode(&job.records())?).map_err(|_| Error::Protocol)?;
        extraction = Some(job);
        text
    };
    let input = if through.is_some() {
        "Produce the summary for my review."
    } else {
        "Propose at most eight stable facts."
    };
    let preview = Helper {
        profile: &profile,
        privacy: &privacy,
        generation: store.binding().owner_generation,
        now: client.now(),
        session: &store.binding().session_id,
        max_bytes: 65536,
    }
    .prepare(&source, input)?;
    print_json(preview.plan())?;
    if line(
        "Review this single helper operation and possible charges. The provider may retain your data. Type send to continue.",
    )? != "send"
    {
        return Err(Error::Cancelled);
    }
    store.guard_context(revision, epoch)?;
    let (lines, mut input) = mpsc::channel(1);
    std::thread::spawn(move || {
        while let Ok(line) = line("") {
            if lines.blocking_send(line).is_err() {
                break;
            }
        }
    });
    let runtime = runtime()?;
    let answer=runtime.block_on(async{
        let spend=Spend::new(profile.route.cap_micros);
        let id=RequestId::new("reviewed-helper")?;
        let (tx,mut rx)=mpsc::channel(4);
        let send=preview.send(&client,&spend,&id,&mut rx,|text|eprint!("{text:?}"));
        tokio::pin!(send);
        loop{
            tokio::select!{
                outcome=&mut send=>break outcome,
                control=input.recv()=>{
                    let op=match control.as_deref(){
                        Some("retry")=>Control::ApproveRetry,Some("off")=>Control::DisableRetries,
                        Some("wait")=>Control::WaitLonger(60000),Some("stop")|None=>return Err(Error::Cancelled),
                        _=>continue
                    };
                    tx.try_send(op).map_err(|_|Error::Busy)?
                }
            }
        }
    })?;
    eprintln!(
        "\nReported estimate {:?} millionths. Compare against the sources above. Enter save to accept.",
        answer.cost_micros
    );
    if input.blocking_recv().as_deref() != Some("save") {
        return Err(Error::Cancelled);
    }
    store.guard_context(revision, epoch)?;
    match (digest, extraction) {
        (Some(original), None) => print_json(&store.confirm_summary(
            &original,
            &profile.model,
            answer.text(),
            &privacy,
        )?),
        (None, Some(job)) => {
            let facts = decode::<Vec<Fact>>(answer.text().as_bytes())?;
            print_json(
                &store
                    .library(&privacy, time())
                    .settle(&job, &profile.model, &facts)?,
            )
        }
        _ => Err(Error::Protocol),
    }
}
