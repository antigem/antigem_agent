use super::*;
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Display {
    Prompt(Vec<Block>),
    Tool {
        locations: Vec<Value>,
        content: Vec<Value>,
    },
    Artifacts(Vec<ArtifactId>),
    Plan(Value),
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Block {
    Inline(Value),
    Image(ArtifactId),
}
impl Block {
    fn render(self, session: &Open) -> Answer {
        match self {
            Self::Inline(v) => Ok(v),
            Self::Image(id) => {
                #[cfg(feature = "media")]
                {
                    use base64::{Engine, engine::general_purpose::STANDARD};
                    let s = session.store();
                    let item = s.artifact(&id)?;
                    if item.bytes > 1024 * 1024 {
                        return Err(Fault::LIMIT);
                    }
                    let raw = antigem_media::pixels::load(s, &item)?;
                    Ok(
                        json!({"type":"image","mimeType":"image/png","data":STANDARD.encode(raw.as_bytes())}),
                    )
                }
                #[cfg(not(feature = "media"))]
                {
                    let _ = (id, session);
                    Err(Fault::PARAMS)
                }
            }
        }
    }
}
pub(super) fn commands() -> Value {
    json!({"sessionUpdate":"available_commands_update","availableCommands":[
        {"name":"help","description":"List supported commands without a provider request"},
        {"name":"status","description":"Show this session's model, mode and local usage"},
        {"name":"context","description":"Show the context window and memory policy"}
    ]})
}
pub(super) fn text(value: &str) -> Value {
    json!({"type":"text","text":value})
}
pub(super) fn content(value: &str) -> Value {
    json!({"type":"content","content":text(value)})
}
pub(super) async fn emit(peer: &Peer, id: &SessionId, update: Value) -> Answer<()> {
    peer.notify("session/update", json!({"sessionId":id,"update":update}))
        .await
}
pub(super) fn tool_id(run: &RunId, call: &CallId) -> Result<String> {
    Ok(format!("call-{}", &stamp(&(run, call))?[..32]))
}
fn kind(name: &str) -> &'static str {
    match name {
        "client_read_file" | "read_file" | "list_files" => "read",
        "apply_patch" | "client_apply_patch" => "edit",
        "search" => "search",
        "client_terminal" => "execute",
        "generate_image" | "edit_image" | "view_image" | "call_tool" => "fetch",
        _ => "other",
    }
}
pub(super) async fn publish(
    peer: &Peer,
    session: &Open,
    from: u64,
    to: u64,
    replay: bool,
    stop: &Stop,
    privacy: &Privacy,
) -> Answer<()> {
    let s = session.store();
    if from > to {
        return Err(Fault::CONFLICT);
    }
    if from == to {
        return Ok(());
    }
    let _lease = peer
        .budget()
        .reserve(Kind::Stream, Some(session.id()), MAX_MESSAGE as u64 * 4)?;
    for seq in from + 1..=to {
        stop.check()?;
        let event = s.event(seq)?;
        let key = || {
            tool_id(
                &event.run_id,
                event.call_id.as_ref().ok_or(Error::Protocol)?,
            )
        };
        let value = match event.data {
            Data::TurnAccepted { text: body } if replay => {
                let items = match session.editor.detail::<Display>(seq)? {
                    Some(Display::Prompt(items)) => items,
                    _ => vec![Block::Inline(text(&privacy.clean(&body)))],
                };
                for item in items {
                    stop.check()?;
                    let block = item.render(session)?;
                    if block["type"] != "image" {
                        privacy.validate_json(&block)?
                    }
                    emit(
                        peer,
                        session.id(),
                        json!({"sessionUpdate":"user_message_chunk","content":block}),
                    )
                    .await?
                }
                continue;
            }
            Data::TextDelta { text: body } => {
                json!({"sessionUpdate":"agent_message_chunk","content":text(&privacy.clean(&body))})
            }
            Data::Answered { text: body } if replay => {
                json!({"sessionUpdate":"user_message_chunk","content":text(&privacy.clean(&body))})
            }
            Data::CallProposed { name } => {
                let mut v = json!({"sessionUpdate":"tool_call","toolCallId":key()?,"name":name,"title":name,"kind":kind(&name),"status":"pending"});
                if let Some(Display::Tool { locations, content }) = session.editor.detail(seq)? {
                    v["locations"] = json!(locations);
                    v["content"] = json!(content);
                }
                privacy.validate_json(&v)?;
                v
            }
            Data::EffectStarted { .. } => {
                json!({"sessionUpdate":"tool_call_update","toolCallId":key()?,"status":"in_progress"})
            }
            Data::QuestionPending { question, .. } => {
                json!({"sessionUpdate":"tool_call_update","toolCallId":key()?,"content":[content(&privacy.clean(&question))]})
            }
            Data::ToolResultReady {
                status,
                content: body,
            } => {
                let mut items = vec![content(&privacy.clean(&body))];
                match session.editor.detail(seq)? {
                    Some(Display::Plan(v)) => emit(peer, session.id(), v).await?,
                    Some(Display::Artifacts(artifacts)) => {
                        for id in artifacts {
                            let block = Block::Image(id).render(session)?;
                            items.push(json!({"type":"content","content":block}));
                        }
                    }
                    _ => {}
                }
                json!({"sessionUpdate":"tool_call_update","toolCallId":key()?,"status":if status==Status::Success{"completed"}else{"failed"},"content":items})
            }
            _ => continue,
        };
        emit(peer, session.id(), value).await?;
    }
    Ok(())
}
pub(super) async fn permission(
    peer: &Peer,
    id: &SessionId,
    call: &str,
    title: &str,
    preview: &str,
    stop: &Stop,
    ms: u64,
) -> Answer<bool> {
    let request = json!({"sessionId":id,"toolCall":{"toolCallId":call,"title":title,"status":"pending","content":[content(preview)]},
        "options":[{"optionId":"allow","name":"Allow once","kind":"allow_once"},{"optionId":"deny","name":"Deny","kind":"reject_once"}]});
    let approval = peer
        .ask("session/request_permission", request, stop, ms)
        .await?;
    stop.check()?;
    let outcome = &approval["outcome"];
    match outcome["outcome"].as_str() {
        Some("cancelled") => Err(Fault::CANCELLED),
        Some("selected") => match outcome["optionId"].as_str() {
            Some("allow") => Ok(true),
            Some("deny") => Ok(false),
            _ => Err(Fault::DENIED),
        },
        _ => Err(Fault::DENIED),
    }
}
pub(super) async fn authorize(
    peer: &Peer,
    id: &SessionId,
    title: &str,
    preview: &str,
    stop: &Stop,
    ms: u64,
) -> Answer<()> {
    let key = random_id("transfer")?;
    emit(peer,id,json!({"sessionUpdate":"tool_call","toolCallId":key,"title":title,"kind":"fetch","status":"pending"})).await?;
    let result = permission(peer, id, &key, title, preview, stop, ms).await;
    let allowed = matches!(result, Ok(true));
    if !stop.cancelled() {
        emit(peer,id,json!({"sessionUpdate":"tool_call_update","toolCallId":key,"status":if allowed{"completed"}else{"failed"}})).await?;
    }
    if result? { Ok(()) } else { Err(Fault::DENIED) }
}
