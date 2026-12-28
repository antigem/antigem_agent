//! One coordinator route per external child. No fallback to an API or
//! native integration when the chosen peer is unavailable.
use super::*;
use antigem_agents::{
    Backend, Charge, Config, Executor, Findings, LocalFuture, Outcome, PeerKind, Run, Support,
};
use antigem_native::workspace::Workspace;
use std::path::{Path, PathBuf};
use tokio::sync::{mpsc, oneshot};

type Pending = (Permission, oneshot::Sender<Option<String>>);
struct Forward(mpsc::Sender<Pending>);
impl Interaction for Forward {
    fn choose(&self, p: Permission) -> rpc::LocalTask<Option<String>> {
        let (tx, rx) = oneshot::channel();
        if self.0.try_send((p, tx)).is_err() {
            return Box::pin(async { None });
        }
        Box::pin(async move { rx.await.ok().flatten() })
    }
}
pub struct Router {
    fallback: Rc<dyn Executor>,
    profiles: BTreeMap<RequestId, Profile>,
    root: PathBuf,
    guard: Privacy,
}
impl Router {
    pub fn new(fallback: Rc<dyn Executor>, root: &Path, guard: Privacy) -> Self {
        Self {
            fallback,
            profiles: BTreeMap::new(),
            root: root.into(),
            guard,
        }
    }
    /// Register only profiles whose declared destination matches the
    /// coordinator's exact account, model and host. Discovery never launches.
    pub fn register(
        &mut self,
        key: &RequestId,
        profile: Profile,
        config: &Config,
    ) -> Result<Support> {
        let target = config.targets.get(key).ok_or(Error::Unavailable)?;
        let Backend::Peer {
            protocol: PeerKind::Acp,
            profile: id,
            revision,
            provider,
            account,
            model,
            ..
        } = &target.backend
        else {
            return Err(Error::WrongBinding);
        };
        if !profile.files.is_empty()
            || profile.form
            || profile.disabled
            || target.disabled
            || target.host != profile.host
            || id != &profile.id
            || *revision != profile.revision
            || provider != &profile.provider
            || account != &profile.account
            || profile.model.as_ref() != Some(model)
            || target.isolated_workspace.is_some()
            || target.max_micros.is_some()
            || config.limits.limit_micros.is_some()
        {
            return Err(Error::Denied);
        }
        if self.profiles.contains_key(key) {
            return Err(Error::RequestConflict);
        }
        let mut support = Support::local(Workspace::identity(&self.root)?);
        support.guarded = false;
        support.lineage = false;
        if profile.permissions {
            support.tools.insert("acp_permission".into());
        }
        support.policy(&profile)?;
        for (name, server) in &profile.servers {
            support.server(name, server)?;
            if matches!(server, Server::Stdio { .. }) {
                support.process_servers.insert(name.clone());
            }
        }
        profile.review(&self.root, &target.host, BTreeSet::new(), &self.guard)?;
        self.profiles.insert(key.clone(), profile);
        Ok(support)
    }
    async fn external(&self, run: &Run, profile: &Profile) -> Result<(Outcome, Findings)> {
        let detail = run.status()?;
        let role = &run.coordinator().config().roles[&detail.receipt.role];
        let (task, context) = run.assignment(run.now())?;
        if detail.destination.host != run.coordinator().owner().host
            || !role.allow_unmediated
            || !role.children.is_empty()
            || role.tools.iter().any(|t| t != "acp_permission")
            || role.max_micros.is_some()
            || !context.attachments.is_empty()
            || !role.settings.is_empty()
            || !role.source_ids.is_empty()
            || role.package.is_some()
        {
            return Err(Error::Denied);
        }
        let path = self.root.clone();
        let selected = role.servers.clone();
        let guard = self.guard.clone();
        let host = detail.destination.host.clone();
        let config = profile.clone();
        if profile.id != detail.destination.profile
            || profile.revision != detail.destination.revision
            || profile.account != detail.destination.account
            || profile.provider != detail.destination.provider
            || profile.model.as_ref() != Some(&detail.destination.model)
        {
            return Err(Error::WrongBinding);
        }
        let launch =
            tokio::task::spawn_blocking(move || config.review(&path, &host, selected, &guard))
                .await
                .map_err(|_| Error::Interrupted)??;
        if launch.workspace != detail.destination.workspace {
            return Err(Error::WrongBinding);
        }
        if !run
            .ask(
                "acp_launch",
                launch.preview().into(),
                run.now().saturating_add(60000),
            )
            .await?
        {
            return Err(Error::Denied);
        }
        let stamp = launch.stamp().to_owned();
        let (tx, mut rx) = mpsc::channel(1);
        let mut client = tokio::select! {
            r=launch.approve(&stamp,Rc::new(Forward(tx)))=>r?,
            e=run.stopped()=>return Err(e),
        };
        tokio::select! {
            r=client.create()=>{r?;}
            e=run.stopped()=>return Err(e),
        }
        let text = if role.instructions.is_some() || !context.sources.is_empty() {
            serde_json::to_string(
                &json!({"task":task.text,"role":role.instructions,"selected":context.sources}),
            )
            .map_err(|_| Error::Protocol)?
        } else {
            task.text
        };
        if text.len() > 65536
            || role
                .context_tokens
                .is_some_and(|n| text.len().div_ceil(3) > n as usize)
        {
            return Err(Error::Budget);
        }
        self.guard.require_clean(&text)?;
        let review=json!({"profile":profile.id,"model":profile.model,"account":profile.account,"prompt":text,"billing":"external, unknown"}).to_string();
        if !run
            .ask("acp_prompt", review, run.now().saturating_add(60000))
            .await?
        {
            return Err(Error::Denied);
        }
        run.check(run.now())?;
        run.attempt(1, run.now())?;
        run.upload(run.now())?;
        let stop = Stop::default();
        let response = {
            let prompt = client.prompt(&text, &stop);
            tokio::pin!(prompt);
            loop {
                tokio::select! {
                    biased;
                    _=run.stopped(),if !stop.cancelled()=>stop.cancel(),
                    reply=&mut prompt=>break reply?,
                    Some((permission,answer))=rx.recv()=>{
                        let mut yes=permission.options.iter().filter(|o|o.kind=="allow_once");
                        let first=yes.next();
                        let selected=if first.is_some()&&yes.next().is_none()&&!stop.cancelled()&&!answer.is_closed()
                            && run.tool("acp_permission",None,run.now()).is_ok(){
                            let preview=serde_json::to_string(&permission).map_err(|_|Error::Protocol)?;
                            let granted=run.ask("acp_permission",preview,run.now().saturating_add(55000)).await.unwrap_or(false);
                            permission.options.iter().find(|o|o.kind==if granted{"allow_once"}else{"reject_once"}).map(|o|o.id.clone())
                        }else{None};
                        let _=answer.send(selected);
                    }
                }
            }
        };
        run.settle(Charge::Unknown(None), 0, 0, run.now())?;
        let outcome = match response.reason.as_str() {
            "end_turn" => Outcome::Completed,
            "refusal" => Outcome::Refused,
            "cancelled" => Outcome::Cancelled,
            _ => Outcome::Partial,
        };
        let mut summary = response.text;
        let mut risks =
            vec!["External process. Billing and unmediated effects are unverified.".into()];
        if summary.len() > 8192 {
            let mut end = 8192;
            while !summary.is_char_boundary(end) {
                end -= 1
            }
            summary.truncate(end);
            risks.push("Summary truncated at the child report limit.".into());
        }
        Ok((
            outcome,
            Findings {
                summary,
                risks,
                ..Default::default()
            },
        ))
    }
}
impl Executor for Router {
    fn execute(&self, run: Run) -> LocalFuture<'_, ()> {
        Box::pin(async move {
            let id = run.status()?.receipt.target;
            let Some(profile) = self.profiles.get(&id) else {
                if matches!(
                    run.coordinator().config().targets[&id].backend,
                    Backend::Peer {
                        protocol: PeerKind::Acp,
                        ..
                    }
                ) {
                    let at = run.now();
                    return run.finish(
                        Outcome::Failed,
                        Findings::default(),
                        Some(Error::Unavailable),
                        at,
                    );
                }
                return self.fallback.execute(run).await;
            };
            let result = self.external(&run, profile).await;
            let at = run.now();
            match result {
                Ok((outcome, findings)) => run.finish(outcome, findings, None, at),
                Err(e) => run.finish(
                    if e == Error::Denied {
                        Outcome::Refused
                    } else {
                        Outcome::Failed
                    },
                    Findings::default(),
                    Some(e),
                    at,
                ),
            }
        })
    }
}
