//! Media commands never inherit a text provider's account.
use crate::{
    live,
    profile::{print_json, read},
};
use antigem_contract::*;
use antigem_engine::budget::Budget;
use antigem_media::{
    pixels::{self, Picker, Transform},
    request::{self, Grant, ImageProfile, Prepared, Request},
    run::{Output, Progress},
};
use antigem_native::http::{Client, Control};
use antigem_providers::{editor::OperationKind, privacy::Privacy};
use antigem_store::{Database, SqlStore, random_id};
use std::{fs::File, io::Write, path::Path};

pub fn profile(path: &str) -> Result<ImageProfile> {
    decode(&read(File::open(path).map_err(|_| Error::Unavailable)?)?)
}
struct Selected<'a>(&'a str);
impl Picker for Selected<'_> {
    type Reader = File;
    fn selected(self) -> Result<File> {
        let path = Path::new(self.0);
        if !std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
            return Err(Error::Denied);
        }
        let f = File::open(path).map_err(|_| Error::Unavailable)?;
        if !f
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= pixels::COMPRESSED_LIMIT)
        {
            return Err(Error::Denied);
        }
        Ok(f)
    }
}
pub fn grant(plan: &Prepared) -> Grant {
    let view = plan.preview();
    Grant {
        approval: view.approval.clone(),
        actor: view.actor.clone(),
        request: view.id.clone(),
        destination: view.destination.clone(),
        model: view.model.clone(),
        allow_pixels: view.source.is_some(),
        allow_hosted: view.hosted_parent.is_some(),
        max_micros: view.amount_micros,
    }
}
pub fn progress(event: Progress) {
    match event {
        Progress::Received { .. } => {}
        Progress::Preview {
            width,
            height,
            local,
        } => eprintln!("Temporary preview {width} × {height}\n{local}"),
        other => eprintln!("{other:?}"),
    }
}
pub fn input_preview(store: &SqlStore, prepared: &Prepared) -> Result<String> {
    let mut text = String::new();
    for (name, image) in [
        ("Source", &prepared.preview().source),
        ("Mask", &prepared.preview().mask),
    ] {
        if let Some(image) = image {
            let ascii = pixels::local_preview(store, &image.artifact)?;
            text.push_str(&format!(
                "{name} local sample (inspect the saved PNG for full detail)\n{ascii}"
            ));
        }
    }
    Ok(text)
}
fn submit(
    store: &SqlStore,
    client: &Client,
    privacy: &Privacy,
    prepared: Prepared,
) -> Result<Output> {
    print_json(prepared.preview())?;
    print_json(prepared.plan())?;
    eprintln!("{}", input_preview(store, &prepared)?);
    if live::line("Type transfer to allow these exact inputs, destination and possible charge.")?
        != "transfer"
    {
        return Err(Error::Cancelled);
    }
    let decision = grant(&prepared);
    let job = prepared.approve(store, decision, client.now())?;
    let (tx, mut rx) = tokio::sync::mpsc::channel(4);
    std::thread::spawn(move || {
        loop {
            let c = match live::line("").as_deref() {
                Ok("stop") | Err(_) => Control::Cancel,
                Ok("wait") => Control::WaitLonger(60000),
                Ok("off") => Control::DisableRetries,
                Ok("retry") => Control::ApproveRetry,
                _ => continue,
            };
            if tx.blocking_send(c).is_err() || matches!(c, Control::Cancel) {
                break;
            }
        }
    });
    live::runtime()?.block_on(job.run(store, client, privacy, &mut rx, progress))
}
pub fn run(args: &[String]) -> Result<()> {
    if args.len() < 2 {
        return Err(Error::InvalidMessage);
    }
    let actor = ActorId::new("operator")?;
    let db = Database::open(Path::new(&args[1]), Budget::process())?;
    if args[0] == "new" && args.len() == 2 {
        let s = db.create(
            &actor,
            Binding {
                thread_id: ThreadId::new(random_id("thread")?)?,
                session_id: SessionId::new(random_id("session")?)?,
                host: HostId::new("desktop")?,
                workspace: WorkspaceId::new("media")?,
                provider: ProviderId::new("local")?,
                account: AccountId::new("local")?,
                profile: ProfileId::new("media")?,
                owner_generation: 1,
            },
        )?;
        return print_json(s.binding());
    }
    let s = db.attach(
        &actor,
        &SessionId::new(args.get(2).ok_or(Error::InvalidMessage)?)?,
    )?;
    let artifact = |name: &str| s.artifact(&ArtifactId::new(name)?);
    match (args[0].as_str(), &args[3..]) {
        ("import" | "mask", [file, ..]) if args.len() <= 5 => {
            let t = args
                .get(4)
                .map(|v| serde_json::from_str::<Transform>(v).map_err(|_| Error::InvalidMessage))
                .transpose()?
                .unwrap_or_default();
            let image = pixels::select(&s, Selected(file), t, args[0] == "mask")?;
            if let Err(e) = s.attach_artifact(&image.artifact, "user") {
                let _ = s.release(&image.artifact.id);
                return Err(e);
            }
            print_json(&image)
        }
        ("preview", [id]) => {
            let a = artifact(id)?;
            print_json(&a)?;
            println!("{}", pixels::local_preview(&s, &a)?);
            Ok(())
        }
        ("thumbnail", [id, side]) => {
            let image = pixels::thumbnail(
                &s,
                &artifact(id)?,
                side.parse().map_err(|_| Error::InvalidMessage)?,
            )?;
            print_json(&image)
        }
        ("release", [id]) => s.release(&ArtifactId::new(id)?),
        ("save", [id, destination, choice]) if choice == "confirm" => {
            let a = artifact(id)?;
            let data = pixels::load(&s, &a)?;
            if !destination.to_ascii_lowercase().ends_with(".png") {
                return Err(Error::InvalidMessage);
            }
            let mut opts = std::fs::OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            let mut f = opts
                .open(destination)
                .map_err(|_| Error::RevisionConflict)?;
            f.write_all(data.as_bytes())
                .and_then(|_| f.sync_all())
                .map_err(|_| Error::Storage)
        }
        ("receipt", [id]) => print_json(
            &s.media_job(&RequestId::new(id)?)?
                .ok_or(Error::Unavailable)?,
        ),
        ("plan" | "run", [config, file]) => {
            let p = profile(config)?;
            let r: Request = decode(&read(File::open(file).map_err(|_| Error::Unavailable)?)?)?;
            if args[0] == "plan" {
                let prepared = request::prepare(&s, &p, r, &Privacy::default(), 0)?;
                print_json(prepared.preview())?;
                eprintln!("{}", input_preview(&s, &prepared)?);
                return Ok(());
            }
            let action = r.action.operation();
            let (client, guard) =
                live::connect_scoped(&p.transport(&r.model, action)?, p.scope(&r.model, action)?)?;
            let prepared = request::prepare(&s, &p, r, &guard, client.now())?;
            let result = submit(&s, &client, &guard, prepared)?;
            print_json(&result)?;
            result.error.map_or(Ok(()), Err)
        }
        ("poll", [config, id]) => {
            let p = profile(config)?;
            let id = RequestId::new(id)?;
            let old = s.media_job(&id)?.ok_or(Error::Unavailable)?;
            let action = OperationKind::Status;
            let (client, guard) = live::connect_scoped(
                &p.transport(&old.model, action)?,
                p.scope(&old.model, action)?,
            )?;
            let prepared = request::resume(&s, &p, &id, &guard, client.now())?;
            let result = submit(&s, &client, &guard, prepared)?;
            print_json(&result)?;
            result.error.map_or(Ok(()), Err)
        }
        _ => Err(Error::InvalidMessage),
    }
}

#[cfg(target_os = "linux")]
pub mod coding {
    use super::*;
    use antigem_engine::{Call, Session, SessionStore};
    use antigem_media::request::Action;
    use antigem_native::workspace::{ServiceReview, Workspace};
    use serde_json::{Value, json};
    use std::collections::BTreeMap;
    pub struct Tools {
        profile: ImageProfile,
        session: SqlStore,
        clients: Vec<(String, Action, Client, Privacy)>,
    }
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Arguments {
        model: String,
        prompt: String,
        source: Option<ArtifactId>,
        mask: Option<ArtifactId>,
    }
    fn name(a: Action) -> &'static str {
        match a {
            Action::Generate => "generate_image",
            Action::Edit => "edit_image",
            Action::Vision => "view_image",
        }
    }
    impl Tools {
        pub fn open(path: &str, store: &SqlStore) -> Result<Self> {
            let p = profile(path)?;
            let mut clients = vec![];
            for m in &p.models {
                for &a in &m.actions {
                    if clients.len() >= 16
                        || clients
                            .iter()
                            .any(|(model, action, _, _)| model == &m.id && *action == a)
                    {
                        return Err(Error::InvalidMessage);
                    }
                    let operation = a.operation();
                    let (client, guard) = live::connect_scoped(
                        &p.transport(&m.id, operation)?,
                        p.scope(&m.id, operation)?,
                    )?;
                    clients.push((m.id.clone(), a, client, guard));
                }
            }
            if clients.is_empty() {
                return Err(Error::Unavailable);
            }
            Ok(Self {
                profile: p,
                session: store.clone(),
                clients,
            })
        }
        pub fn register(&self, map: &mut BTreeMap<String, Value>) {
            for action in [Action::Generate, Action::Edit, Action::Vision] {
                let models = self
                    .clients
                    .iter()
                    .filter(|(_, a, _, _)| *a == action)
                    .map(|(id, ..)| id.as_str())
                    .collect::<Vec<_>>();
                if models.is_empty() {
                    continue;
                }
                let mut fields =
                    json!({"model":{"type":"string","enum":models},"prompt":{"type":"string"}});
                let mut required = vec!["model", "prompt"];
                if action != Action::Generate {
                    fields["source"] = json!({"type":"string","description":"Granted image artifact ID in this session"});
                    required.push("source")
                }
                if action == Action::Edit && self.profile.format == request::Format::Images {
                    fields["mask"] = json!({"type":"string","description":"Optional matching PNG alpha-mask artifact ID"});
                }
                map.insert(name(action).into(),json!({"name":name(action),"description":"Request one separately approved image operation. Pass handles only. No automatic save to project.","parameters":{"type":"object","properties":fields,"required":required,"additionalProperties":false}}));
            }
        }
        pub fn handles(&self, tool: &str) -> bool {
            self.clients
                .iter()
                .any(|(_, action, ..)| name(*action) == tool)
        }
        pub fn propose(&self, call: &Call, mut review: ServiceReview) -> Result<Pending> {
            if review.call() != call {
                return Err(Error::Denied);
            }
            let args: Arguments = serde_json::from_value(call.arguments.clone())
                .map_err(|_| Error::InvalidMessage)?;
            let index = self
                .clients
                .iter()
                .position(|(model, action, ..)| *model == args.model && name(*action) == call.name)
                .ok_or(Error::Denied)?;
            let (_, action, client, guard) = &self.clients[index];
            let request = Request {
                id: RequestId::new(random_id("media")?)?,
                model: args.model,
                prompt: args.prompt,
                source: args.source,
                mask: args.mask,
                action: *action,
                count: 1,
            };
            let prepared =
                request::prepare(&self.session, &self.profile, request, guard, client.now())?;
            let text = format!(
                "{}\n{}",
                serde_json::to_string_pretty(prepared.preview())
                    .map_err(|_| Error::InvalidMessage)?,
                input_preview(&self.session, &prepared)?
            );
            review.describe(text)?;
            Ok(Pending {
                index,
                review,
                prepared,
            })
        }
        pub async fn execute<S: SessionStore>(
            &self,
            pending: Pending,
            session: &mut Session<S>,
            workspace: &mut Workspace,
            now: impl Fn() -> antigem_engine::Clock,
            rx: &mut tokio::sync::mpsc::Receiver<String>,
            panel: &mut crate::side::Panel,
        ) -> Result<()> {
            #[cfg(feature = "agents")]
            let mut cost = panel
                .tree
                .as_ref()
                .map(|c| {
                    if pending.prepared.preview().currency != c.config().limits.currency {
                        return Err(Error::Budget);
                    }
                    crate::agents::Cost::start(
                        c,
                        antigem_agents::Category::Image,
                        pending.prepared.plan(),
                    )
                })
                .transpose()?;
            let permit = session.begin(now())?;
            let (_, _, client, guard) = &self.clients[pending.index];
            let run=async{
                workspace.authorize_service(pending.review,&permit,now())?;
                let decision=grant(&pending.prepared);
                let job=pending.prepared.approve(&self.session,decision,client.now())?;
                let(tx,mut controls)=tokio::sync::mpsc::channel(8);
                let run=job.run_as_tool_observed(&permit,&self.session,client,guard,&mut controls,progress,|_n|{
                    #[cfg(feature="agents")]
                    if let Some(c)=&mut cost{c.observe(_n)?;}
                    Ok(())
                });
                tokio::pin!(run);
                let mut stopping=false;
                loop{
                    tokio::select!{
                        result=&mut run=>return result,
                        input=rx.recv(),if !stopping=>{
                            let decision=match input.as_deref(){
                                Some(text) if panel.handle(text)=>continue,
                                None=>{stopping=true;Control::Cancel},
                                Some("off")=>Control::DisableRetries,Some("wait")=>Control::WaitLonger(60000),Some("retry")=>Control::ApproveRetry,
                                _=>continue
                            };
                            tx.send(decision).await.map_err(|_|Error::Cancelled)?;
                        }
                    }
                }
            }.await;
            let (status, content) = match run {
                Ok(out) => {
                    #[cfg(feature = "agents")]
                    if let Some(cost) = cost {
                        cost.image(&out.receipt)
                            .map_err(|_| Error::DeliveryUnknown)?;
                    }
                    let status = if out.receipt.state == antigem_store::MediaState::Review
                        || out.error.is_some()
                    {
                        Status::Uncertain
                    } else {
                        Status::Success
                    };
                    let report = json!({"media_job":out.receipt.request,"state":out.receipt.state,"outputs":out.receipt.outputs,
                        "text":out.text,"charged_micros":out.receipt.charged_micros,"currency":out.receipt.currency});
                    (status, report.to_string())
                }
                Err(e) => (Status::Uncertain, e.to_string()),
            };
            eprintln!("Image action {status:?} {content}");
            let content = if content.len() > 32768 {
                "Result is available in the private media journal.".into()
            } else {
                content
            };
            session.finish(permit, status, content, None, now())?;
            if status == Status::Uncertain {
                return Err(Error::DeliveryUnknown);
            }
            Ok(())
        }
    }
    pub struct Pending {
        pub review: ServiceReview,
        index: usize,
        prepared: Prepared,
    }
}
