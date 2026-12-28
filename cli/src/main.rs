#[cfg(all(feature = "acp-agent", target_os = "linux"))]
mod acp;
#[cfg(all(feature = "agent-mcp", target_os = "linux"))]
mod agent_mcp;
#[cfg(all(feature = "agents", target_os = "linux"))]
mod agents;
mod catalog;
#[cfg(all(feature = "network", target_os = "linux"))]
mod code;
mod database;
mod hosts;
#[cfg(feature = "network")]
mod live;
#[cfg(all(feature = "mcp", target_os = "linux"))]
mod mcp;
#[cfg(feature = "media")]
mod media;
mod memory;
#[cfg(feature = "packages")]
mod packages;
#[cfg(all(feature = "acp-client", target_os = "linux"))]
mod picker;
#[cfg(all(feature = "jobs", target_os = "linux"))]
mod policy;
mod profile;
#[cfg(feature = "network")]
mod side;
mod thread;
use antigem_contract::*;
use antigem_engine::*;
use serde::Deserialize;
use std::io::{self, Read, Write};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recording {
    binding: Binding,
    actor: ActorId,
    command: Command,
    replies: Vec<Vec<Frame>>,
    #[serde(default)]
    stop_after: Option<usize>,
}

fn replay(input: Recording) -> Result<()> {
    let mut session = Session::new(
        Memory::new(input.binding.owner_generation, 4 << 20),
        input.binding,
        input.actor.clone(),
        vec![],
        32,
    )?;
    let mut clock = Clock::default();
    let receipt = session.submit(&input.actor, &input.command, clock)?;
    let mut remaining = input.replies.into_iter();
    let mut count = 0;
    loop {
        if session.state() == State::Finished {
            break;
        }
        if input.stop_after == Some(count) {
            session.submit(
                &input.actor,
                &Command {
                    action: Action::Stop {
                        run_id: receipt.run_id.clone(),
                    },
                    client_request_id: RequestId::new("cli-stop")?,
                    ..input.command.clone()
                },
                clock,
            )?;
            break;
        }
        if session.state() == State::Proposed {
            session.review(&mut DenyAll, clock)?;
            continue;
        }
        let request = session.request().ok_or(Error::Protocol)?.clone();
        let Some(frames) = remaining.next() else {
            session.fail(Error::Interrupted, clock)?;
            break;
        };
        let id = session.dispatch(clock)?;
        for frame in Replay::new(frames).start(&request, &id)? {
            clock.advance(1);
            session.receive(&id, frame, clock)?;
            count += 1;
            if input.stop_after == Some(count) {
                break;
            }
        }
        if session.state() == State::Streaming && input.stop_after != Some(count) {
            session.receive(&id, Frame::Interrupted, clock)?;
        }
    }
    let mut out = io::stdout().lock();
    for event in session.store().events() {
        serde_json::to_writer(&mut out, event).map_err(|_| Error::Unavailable)?;
        writeln!(out).map_err(|_| Error::Unavailable)?;
    }
    Ok(())
}

fn version() -> Result<()> {
    macro_rules! built {
        ($($name:literal),+) => {{
            let mut enabled=Vec::<&str>::new();
            $(if cfg!(feature=$name){enabled.push($name);})+
            enabled
        }};
    }
    let features = built!(
        "acp-agent",
        "acp-client",
        "agent-mcp",
        "agents",
        "jobs",
        "mcp",
        "media",
        "network",
        "packages",
        "rhai",
        "workflow"
    );
    profile::print_json(&serde_json::json!({
        "name":"antigem","version":env!("CARGO_PKG_VERSION"),"license":env!("CARGO_PKG_LICENSE"),
        "os":std::env::consts::OS,"arch":std::env::consts::ARCH,"features":features,
        "schema":antigem_store::SCHEMA,"contract":VERSION,"catalog":antigem_providers::catalog::VERSION,
        "linuxWorkspace":cfg!(all(feature="network",target_os="linux")),
        "acpAgent":cfg!(all(feature="acp-agent",target_os="linux")),
        "acpClient":cfg!(all(feature="acp-client",target_os="linux")),
        "agentMcp":cfg!(all(feature="agent-mcp",target_os="linux"))
    }))
}

fn run() -> Result<()> {
    let mut args = std::env::args().skip(1).collect::<Vec<_>>();
    let (mut media, mut side, mut mcp, mut workflows, mut packages, mut agents) =
        (None, None, None, None, None, None);
    if matches!(
        args.first().map(String::as_str),
        Some("code" | "resume" | "chat")
    ) {
        while args.len() >= 3 {
            let selected = match args[args.len() - 2].as_str() {
                "--images" if args[0] != "chat" => &mut media,
                "--side" => &mut side,
                "--agents" if args[0] != "chat" => &mut agents,
                "--packages" if args[0] != "chat" => &mut packages,
                "--workflows" if args[0] != "chat" => &mut workflows,
                "--mcp" if args[0] != "chat" => &mut mcp,
                _ => break,
            };
            if selected.is_some() {
                return Err(Error::InvalidMessage);
            }
            *selected = args.pop();
            args.pop();
        }
    }
    #[cfg(not(feature = "network"))]
    let _ = side;
    #[cfg(not(all(feature = "network", target_os = "linux")))]
    let _ = (media, mcp, workflows, packages, agents);
    match args.first().map(String::as_str) {
        Some("--version" | "-V") if args.len()==1=>version()?,
        None | Some("--help" | "-h") => println!(
            "AntiGem Agent\n  antigem --version   Show compiled features and platform. Some commands below require optional features.\n  antigem replay < recording.json   Offline event replay, all effects disabled
  antigem profile blank|coding|review URL MODEL
  antigem set PROFILE /recovery/max_retries 0
  antigem profile-copy PROFILE NEW_ID | profile-restore PROFILE OLDER | profile-export PROFILE
  antigem edit PROFILE < changes.json
  antigem compare FIRST.json SECOND.json
  antigem capabilities PROFILE
  antigem recovery PROFILE interactive|no_retries|slow_reasoning
  antigem preview PROFILE [ONE_REQUEST_RULE] < message.txt
  antigem decode PROFILE < response.sse
  antigem code PROFILE ROOT [PRIVATE [POLICY]] [--images MEDIA_PROFILE] [--side PROFILE] [--mcp FILE] [--workflows FILE] [--packages SCOPE] [--agents FILE]   Linux, review each send and effect
  antigem policy preset|capabilities|digest|check ...    Linux jobs build
  antigem resume PRIVATE ID PROFILE ROOT [POLICY] [--images MEDIA_PROFILE] [--side PROFILE] [--mcp FILE] [--workflows FILE] [--packages SCOPE] [--agents FILE]
  antigem media new|import|mask|thumbnail|preview|save|release|plan|run|receipt|poll PRIVATE ...
  antigem acp-recover PRIVATE ROOT SETTINGS ID inspect|export|resolve CURSOR DECISION
  antigem acp discover|digest|connect|history|recover ...    Linux ACP client feature
  antigem --acp PRIVATE ROOT SETTINGS    Linux ACP agent feature, stdio
  antigem agent-mcp serve PRIVATE ROOT CONFIG GRANT [TREE] | connect TICKET    Linux agent-mcp feature
  antigem agents PRIVATE ROOT FILE [TREE]    Linux delegation console
  antigem automatic PRIVATE status|block|unblock
  antigem packages PRIVATE PROFILE list|parse|inspect|install|enable|disable|diff|rollback|search|load ...
  antigem catalog search|info|models|profile|plugins|license|inspect|install|rollback ...
  antigem hosts matrix | PRIVATE ID check|register|status|disable|enable|resolve|retire ... < host.json
  antigem thread PRIVATE session|create|list|THREAD status|turns|preview|dispatch|observe|audit ...
  antigem sessions PRIVATE list|inspect|history|event|workflow|transcript|export|fork|delete|resolve|collect|check ...
  antigem memory PRIVATE ID settings|configure|review|add|correct|show|list|search|forget|compact|snapshot|export ...
  antigem resources PRIVATE show|preset|set|reset ...
  antigem chat PROFILE [--side PROFILE]   Requires network build, terminal and explicit authorization"
        ),
        #[cfg(all(feature="acp-agent",target_os="linux"))]
        Some("--acp")=>acp::serve(&args[1..])?,
        #[cfg(all(feature="acp-client",target_os="linux"))]
        Some("acp")=>picker::run(&args[1..])?,
        #[cfg(all(feature="acp-agent",target_os="linux"))]
        Some("acp-recover")=>acp::recover(&args[1..])?,
        Some("profile"|"profile-copy"|"profile-restore"|"profile-export"|"set"|"preview"|"decode"|"edit"|"compare"|"capabilities"|"recovery")=>profile::command(&args)?,
        #[cfg(feature="network")]
        Some("chat") if (2..=3).contains(&args.len())=>live::chat(&args[1],args.get(2).map(String::as_str),side.as_deref())?,
        #[cfg(all(feature="network",target_os="linux"))]
        Some("code") if (3..=5).contains(&args.len())=>code::open(&args[1],&args[2],args.get(3).map(String::as_str),args.get(4).map(String::as_str),code::Extensions{images:media,side,mcp,workflows,packages,agents})?,
        #[cfg(all(feature="jobs",target_os="linux"))]
        Some("policy")=>policy::run(&args[1..])?,
        #[cfg(feature="media")] Some("media")=>media::run(&args[1..])?,
        #[cfg(all(feature="agent-mcp",target_os="linux"))] Some("agent-mcp")=>agent_mcp::run(&args[1..])?,
        #[cfg(all(feature="agents",target_os="linux"))] Some("agents")=>agents::console(&args[1..])?,
        #[cfg(all(feature="agents",target_os="linux"))] Some("automatic")=>agents::automatic(&args[1..])?,
        #[cfg(feature="packages")] Some("packages")=>packages::run(&args[1..])?,
        Some("catalog")=>catalog::run(&args[1..])?,
        Some("hosts")=>hosts::run(&args[1..])?,
        Some("thread")=>thread::run(&args[1..])?,
        Some("sessions")=>database::sessions(&args[1..])?,
        Some("memory")=>memory::run(&args[1..])?,
        Some("resources")=>database::resources(&args[1..])?,
        #[cfg(all(feature="network",target_os="linux"))]
        Some("resume") if (5..=6).contains(&args.len())=>code::resume(&args[1],&args[2],&args[3],&args[4],args.get(5).map(String::as_str),code::Extensions{images:media,side,mcp,workflows,packages,agents})?,
        Some("replay") if args.len() == 1 => {
            eprintln!("Ready for offline replay");
            let mut input = Vec::new();
            io::stdin()
                .take(MAX_MESSAGE as u64 + 1)
                .read_to_end(&mut input)
                .map_err(|_| Error::Unavailable)?;
            replay(decode(&input)?)?;
        }
        _ => return Err(Error::InvalidMessage),
    }
    Ok(())
}
fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("AntiGem: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
