use super::profile::*;
use antigem_contract::*;
use antigem_engine::{Clock, Frame, Memory, Session, State};
use antigem_native::http::*;
use antigem_providers::{privacy::Privacy, recovery::Delivery};
use std::{
    io::{self, BufRead, IsTerminal, Write},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

pub fn now(client: &Client) -> Clock {
    Clock {
        unix_ms: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64,
        monotonic_ms: client.now(),
    }
}
pub fn line(prompt: &str) -> Result<String> {
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Err(Error::Denied);
    }
    eprint!("{prompt} ");
    io::stderr().flush().map_err(|_| Error::Unavailable)?;
    let mut s = String::new();
    std::io::Read::take(io::stdin().lock(), 65537)
        .read_line(&mut s)
        .map_err(|_| Error::Unavailable)?;
    if s.len() > 65536 || !s.ends_with('\n') {
        return Err(Error::InvalidMessage);
    }
    Ok(s.trim_end_matches(['\r', '\n']).into())
}
pub fn runtime() -> Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| Error::Unavailable)
}
pub fn show(n: &Notice) {
    match n {
        Notice::Frame(Frame::Text(t)) => {
            print!("{t}");
            let _ = io::stdout().flush();
        }
        Notice::Frame(Frame::Usage { input, output }) => {
            eprintln!("\nReported tokens in {input}, out {output}")
        }
        Notice::Frame(Frame::Calls(calls)) => eprintln!("\n{} tool proposals", calls.len()),
        Notice::Frame(_) | Notice::Progress(_) | Notice::Checkpoint(_) => {}
        Notice::Retry { delay_ms, ask } => eprintln!(
            "Retry in at least {delay_ms} ms. {}",
            if *ask {
                "Enter retry to approve."
            } else {
                "Enter off to disable."
            }
        ),
        _ => eprintln!("{n:?}"),
    }
}
pub fn connect(p: &antigem_providers::plan::Profile) -> Result<(Client, Privacy)> {
    connect_scoped(p, p.scope()?)
}
pub fn connect_scoped(
    p: &antigem_providers::plan::Profile,
    scope: Option<antigem_providers::plan::Scope>,
) -> Result<(Client, Privacy)> {
    if p.route.preview_only {
        return Err(Error::Denied);
    }
    let mut vault = EphemeralVault::default();
    let mut privacy = Privacy::default();
    privacy.require_clean(&p.endpoint)?;
    privacy.require_clean(p.account.as_str())?;
    if let Some(scope) = scope {
        if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
            return Err(Error::Denied);
        }
        eprintln!(
            "One-session {:?} credential for {} on {} (input hidden)",
            scope.auth,
            p.account.as_str(),
            scope.endpoint
        );
        let key = console::Term::stderr()
            .read_secure_line()
            .map_err(|_| Error::Authentication)?;
        privacy.register(key.clone())?;
        if matches!(scope.auth, antigem_providers::editor::Auth::Aws { .. }) {
            for part in key.split(':') {
                privacy.register(part.into())?
            }
        }
        vault.set(scope, 1, key)?;
    }
    let client = Client::new(Arc::new(vault), privacy.clone());
    Ok((client, privacy))
}
pub fn chat(path: &str, once: Option<&str>, side: Option<&str>) -> Result<()> {
    tokio::task::LocalSet::new().block_on(&runtime()?, chat_inner(path, once, side))
}
async fn chat_inner(path: &str, once: Option<&str>, side: Option<&str>) -> Result<()> {
    let p = load(path)?;
    let (client, privacy) = connect(&p)?;
    let actor = ActorId::new("operator")?;
    let binding = Binding {
        thread_id: ThreadId::new("local")?,
        session_id: SessionId::new("volatile")?,
        host: HostId::new("desktop")?,
        workspace: WorkspaceId::new("none")?,
        provider: p.provider.clone(),
        account: p.account.clone(),
        profile: p.id.clone(),
        owner_generation: 1,
    };
    let mut session = Session::new(
        Memory::new(1, 16 << 20),
        binding.clone(),
        actor.clone(),
        vec![],
        1,
    )?;
    let mut panel = crate::side::Panel::new(&p, &privacy, side, &binding, None)?;
    let (lines, mut input) = tokio::sync::mpsc::channel(1);
    std::thread::spawn(move || {
        while let Ok(line) = line("") {
            if line == "stop" || lines.blocking_send(line).is_err() {
                break;
            }
        }
    });
    eprint!("Message ");
    let text = loop {
        let value = input.recv().await.ok_or(Error::Cancelled)?;
        if !panel.handle(&value) {
            break value;
        }
    };
    let plan = prepare_once(&p, &request(&p, text.clone()), &privacy, client.now(), once)?;
    let cmd = Command {
        schema_version: VERSION,
        client_request_id: RequestId::new("cli")?,
        expected_owner_generation: 1,
        thread_id: binding.thread_id,
        session_id: binding.session_id,
        action: Action::Send {
            profile_revision: p.revision,
            text: privacy.clean(&text),
        },
    };
    session.submit(&actor, &cmd, now(&client))?;
    print_json(&plan)?;
    panel.committed(&privacy.clean(&text), false);
    eprintln!(
        "Cost unknown. Type send to approve this exact transfer and possible charges. Anything else stops."
    );
    loop {
        let value = input.recv().await.ok_or(Error::Cancelled)?;
        if panel.handle(&value) {
            continue;
        }
        if value != "send" {
            return Err(Error::Cancelled);
        }
        break;
    }
    let mut budget = panel.spend.reserve(plan.manifest().reserved_micros)?;
    let limit = plan.manifest().max_attempts;
    let auth = plan.authorize(1, client.now())?;
    eprintln!("Active controls: stop | wait (+60 seconds once) | off (disable retries) | retry");
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    let mut observer = TurnObserver::default();
    let outcome = {
        let run = client.run(auth, &cmd.client_request_id, 1, limit, &mut rx, |notice| {
            if matches!(
                notice,
                Notice::Progress(antigem_providers::recovery::Stage::Upload)
            ) {
                budget.dispatch()
            }
            observer.apply(&mut session, &notice, now(&client))?;
            show(&notice);
            Ok(())
        });
        tokio::pin!(run);
        let mut stopping = false;
        loop {
            tokio::select! {
                result=&mut run=>break result?,
                value=input.recv(),if !stopping=>{
                    let command=match value.as_deref(){
                        Some(value) if panel.handle(value)=>continue,
                        None=>{stopping=true;Control::Cancel},
                        Some("wait")=>Control::WaitLonger(60000),
                        Some("off")=>Control::DisableRetries,
                        Some("retry")=>Control::ApproveRetry,
                        _=>continue
                    };
                    tx.try_send(command).map_err(|_|Error::Busy)?;
                }
            }
        }
    };
    budget.settle(if outcome.delivery == Delivery::Unsent {
        Some(0)
    } else {
        outcome.cost_micros
    })?;
    panel.finish(&mut input).await;
    println!();
    eprintln!(
        "{} attempt(s), {} ms, delivery {:?}",
        outcome.attempts, outcome.elapsed_ms, outcome.delivery
    );
    if let Some(cost) = outcome.cost_micros {
        eprintln!("Estimated charge in millionths of profile currency: {cost}");
    }
    if let Some(vector) = &outcome.embedding {
        print_json(vector)?;
    }
    if outcome.delivery == Delivery::Unknown {
        eprintln!("The server may still finish or bill this request. No automatic resend.");
    }
    if session.state() == State::Proposed {
        return Err(Error::Denied);
    }
    outcome.error.map_or(Ok(()), Err)
}
