//! A standard ACP editor. No AntiGem extensions or production Rust crates
//! participate in the client. A single approved request goes to its own peer.
#![forbid(unsafe_code)]
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::{AcpAgent, AcpAgentConfig, Agent, Client};
use agent_client_protocol_schema::ProtocolVersion;
use antigem_acp_compat::schema::*;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

fn peer(server: TcpListener) {
    let (socket, addr) = server.accept().expect("loopback");
    assert!(addr.ip().is_loopback());
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut input = BufReader::new(socket);
    let mut headers = String::new();
    while !headers.ends_with("\r\n\r\n") {
        assert!(input.read_line(&mut headers).unwrap() > 0 && headers.len() < 8192);
    }
    assert!(headers.starts_with("POST /approved HTTP/1.1"));
    assert!(!headers.to_ascii_lowercase().contains("authorization:"));
    let size: usize = headers
        .lines()
        .find_map(|l| l.strip_prefix("content-length: "))
        .unwrap()
        .parse()
        .unwrap();
    assert!(size < 65536);
    let mut data = vec![0; size];
    input.read_exact(&mut data).unwrap();
    let request: Value = serde_json::from_slice(&data).unwrap();
    assert_eq!(request["model"], "test-model");
    assert_eq!(
        request["messages"].as_array().unwrap().last().unwrap()["content"],
        "Example question"
    );
    let reply=json!({"choices":[{"message":{"role":"assistant","content":"Standard reply"},"finish_reason":"stop"}]}).to_string();
    write!(input.get_mut(),"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",reply.len(),reply).unwrap()
}
#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir()?;
    let root = home.path().join("root");
    let state = home.path().join("state");
    std::fs::create_dir(&root)?;
    std::fs::create_dir(&state)?;
    std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o700))?;
    let server = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/approved", server.local_addr()?);
    let peer = std::thread::spawn(move || peer(server));
    let config = home.path().join("profile.json");
    let profile = json!({"id":"example","revision":1,"preset":"coding","endpoint":url,"provider":"fake","account":"test",
        "model":"test-model","credential":null,"stream":false,"base":null,"sources":[],"context_tokens":32768,
        "output_reserve":1000,"max_response_bytes":65536,"recovery":{"max_retries":0}});
    std::fs::write(
        &config,
        serde_json::to_vec(
            &json!({"id":"sdk-test","default_model":"chat","models":{"chat":{"name":"Chat","profile":profile}}}),
        )?,
    )?;
    std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o600))?;
    let target = match std::env::args().nth(1).as_deref() {
        Some("release") => "release",
        Some("debug") => "debug",
        _ => return Err("expected debug or release".into()),
    };
    let executable = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(target)
        .join("antigem")
        .canonicalize()?;
    let launch = AcpAgentConfig::new(executable)
        .arg("--acp")
        .arg(state.to_str().unwrap())
        .arg(root.to_str().unwrap())
        .arg(config.to_str().unwrap())
        .env("HOME", home.path().to_str().unwrap());
    let transcript = Arc::new(Mutex::new(Vec::<Value>::new()));
    let collected = transcript.clone();
    let check = Client
        .v1()
        .on_receive_notification(
            async move |m: SessionNotification, _| {
                collected
                    .lock()
                    .unwrap()
                    .push(serde_json::to_value(m.update).unwrap());
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |m: RequestPermissionRequest, respond, _| {
                let request = serde_json::to_value(&m).unwrap().to_string();
                assert!(
                    request.contains("127.0.0.1")
                        && request.contains("Example question")
                        && request.contains("approved")
                );
                let selection = m
                    .options
                    .iter()
                    .find(|p| p.kind == PermissionOptionKind::AllowOnce)
                    .unwrap();
                let accepted = SelectedPermissionOutcome::new(selection.option_id.clone());
                respond.respond(RequestPermissionResponse::new(
                    RequestPermissionOutcome::Selected(accepted),
                ))
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(
            AcpAgent::new(launch),
            async move |connection: ConnectionTo<Agent>| {
                let hello = connection
                    .send_request(InitializeRequest::new(ProtocolVersion::V1))
                    .block_task()
                    .await?;
                assert_eq!(hello.protocol_version, ProtocolVersion::V1);
                assert!(hello.agent_capabilities.load_session);
                assert!(hello.auth_methods.is_empty());
                let created = connection
                    .send_request(NewSessionRequest::new(root.clone()))
                    .block_task()
                    .await?;
                assert!(created.config_options.is_some());
                let id = created.session_id;
                let prompt = PromptRequest::new(
                    id.clone(),
                    vec![ContentBlock::Text(TextContent::new("Example question"))],
                );
                let response = connection.send_request(prompt).block_task().await?;
                assert_eq!(response.stop_reason, StopReason::EndTurn);
                connection
                    .send_request(CloseSessionRequest::new(id.clone()))
                    .block_task()
                    .await?;
                connection
                    .send_request(LoadSessionRequest::new(id.clone(), root))
                    .block_task()
                    .await?;
                connection
                    .send_request(CloseSessionRequest::new(id))
                    .block_task()
                    .await?;
                Ok(())
            },
        );
    tokio::time::timeout(Duration::from_secs(15), check).await??;
    peer.join().unwrap();
    let log = transcript.lock().unwrap();
    assert_eq!(
        log.iter()
            .filter(|u| u["content"]["text"] == "Standard reply")
            .count(),
        2
    );
    assert_eq!(
        log.iter()
            .filter(|u| u["sessionUpdate"] == "user_message_chunk"
                && u["content"]["text"] == "Example question")
            .count(),
        1
    );
    println!(
        "Pinned SDK v1 editor passed negotiation, new, permission, prompt, close and full history replay"
    );
    Ok(())
}
