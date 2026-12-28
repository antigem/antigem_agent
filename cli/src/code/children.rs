//! Bind optional services to an isolated child session. A parent workflow
//! and a child workflow share the same step reviewer and effect journal.
use super::*;
#[cfg(feature = "mcp")]
use crate::mcp::{ChildServers, Connections};
use antigem_agents::{
    Findings, Id, LocalFuture, Role, Run, Support,
    local::{Prepared, Schemas, Services, Surface},
};
use antigem_native::workspace::ServiceReview;
use std::rc::Rc;
#[cfg(feature = "mcp")]
type Catalog = antigem_mcp::catalog::Surface;

pub(crate) struct Extensions {
    pub privacy: Privacy,
    #[cfg(feature = "mcp")]
    pub servers: ChildServers,
}
struct Child {
    #[cfg(feature = "workflow")]
    privacy: Privacy,
    #[cfg(feature = "workflow")]
    client: Rc<Client>,
    #[cfg(feature = "workflow")]
    policy: Option<antigem_flow::Policy>,
    #[cfg(feature = "workflow")]
    resolved: Option<antigem_flow::Resolved>,
    #[cfg(feature = "mcp")]
    profile: Profile,
    #[cfg(feature = "mcp")]
    servers: Option<Connections>,
    #[cfg(feature = "mcp")]
    catalog: Rc<Catalog>,
}
impl Services for Extensions {
    fn supported(&self, _target: &Id, support: &mut Support) -> Result<()> {
        #[cfg(feature = "workflow")]
        support.tools.insert("execute_workflow".into());
        #[cfg(feature = "mcp")]
        self.servers.support(support)?;
        Ok(())
    }
    fn bind<'a>(
        &'a self,
        _run: &'a Run,
        role: &'a Role,
        _profile: &'a Profile,
        _store: &'a SqlStore,
        _client: Rc<Client>,
    ) -> LocalFuture<'a, Box<dyn Surface>> {
        Box::pin(async move {
            #[cfg(feature = "mcp")]
            let servers = if role.servers.is_empty() {
                None
            } else {
                Some(
                    self.servers
                        .bind(_run, role, _profile, _store, &self.privacy)
                        .await?,
                )
            };
            #[cfg(feature = "workflow")]
            let mut policy = role.workflow.clone().filter(|_| role.has_workflow());
            #[cfg(feature = "workflow")]
            if let Some(p) = &mut policy {
                let available = _store
                    .db()
                    .budget()
                    .child_available(_run.id())
                    .ok_or(Error::StaleOwner)?;
                p.fit_child(available, antigem_native::workspace::FILE_TOOL_BYTES)?;
            }
            let instance = Child {
                #[cfg(feature = "workflow")]
                client: _client,
                #[cfg(feature = "workflow")]
                privacy: self.privacy.clone(),
                #[cfg(feature = "workflow")]
                policy,
                #[cfg(feature = "workflow")]
                resolved: None,
                #[cfg(feature = "mcp")]
                profile: _profile.clone(),
                #[cfg(feature = "mcp")]
                servers,
                #[cfg(feature = "mcp")]
                catalog: Rc::default(),
            };
            Ok(Box::new(instance) as Box<dyn Surface>)
        })
    }
}
impl Surface for Child {
    fn project(&mut self, registry: &mut Schemas) -> Result<()> {
        #[cfg(feature = "mcp")]
        if let Some(service) = &self.servers {
            self.catalog = Rc::new(service.surface(&self.profile)?);
            for (k, v) in &self.catalog.schemas {
                if registry.insert(k.clone(), v.clone()).is_some() {
                    return Err(Error::RequestConflict);
                }
            }
        }
        #[cfg(feature = "workflow")]
        if let Some(policy) = &self.policy {
            let (projected, resolved) = workflow::project(policy, registry)?;
            if !policy
                .tools
                .iter()
                .all(|k| resolved.registry().contains_key(k))
            {
                return Err(Error::Unavailable);
            }
            *registry = projected;
            self.resolved = Some(resolved);
        }
        Ok(())
    }
    fn check(&self) -> Result<()> {
        #[cfg(feature = "mcp")]
        if let Some(service) = &self.servers {
            service.check(&self.catalog)?
        }
        Ok(())
    }
    #[cfg(feature = "mcp")]
    fn deferred(&self) -> Vec<String> {
        let names = self.catalog.deferred();
        #[cfg(feature = "workflow")]
        let names = names.filter(|n| {
            self.policy
                .as_ref()
                .is_none_or(|p| p.mode == antigem_flow::Mode::Hybrid && p.direct.contains(*n))
        });
        names.cloned().collect()
    }
    fn prepare(
        &self,
        call: &Call,
        ws: &mut Workspace,
        _store: &SqlStore,
        now: Clock,
    ) -> Result<Option<Box<dyn Prepared>>> {
        #[cfg(feature = "workflow")]
        if call.name == "execute_workflow" {
            let policy = self.resolved.as_ref().ok_or(Error::Denied)?;
            let pending = workflow::Pending::prepare(ws, _store, policy, call, &self.privacy, now)?;
            return Ok(Some(Box::new(Flow {
                pending,
                client: self.client.clone(),
                privacy: self.privacy.clone(),
                #[cfg(feature = "mcp")]
                service: self.servers.clone(),
                #[cfg(feature = "mcp")]
                catalog: self.catalog.clone(),
            })));
        }
        #[cfg(feature = "mcp")]
        if crate::mcp::name(&call.name) {
            let service = self.servers.as_ref().ok_or(Error::Unavailable)?;
            let pending = service.review(&self.catalog, ws, call, now)?;
            return Ok(Some(Box::new(Remote {
                pending,
                service: service.clone(),
            })));
        }
        Ok(None)
    }
}
#[cfg(feature = "mcp")]
struct Remote {
    pending: crate::mcp::Pending,
    service: Connections,
}
#[cfg(feature = "mcp")]
impl Prepared for Remote {
    fn review(&mut self) -> &mut ServiceReview {
        &mut self.pending.review
    }
    fn execute<'a>(
        self: Box<Self>,
        ws: &'a mut Workspace,
        store: &'a SqlStore,
        permit: &'a Permit,
        run: &'a Run,
        _findings: &'a mut Findings,
        now: Clock,
    ) -> LocalFuture<'a, (Status, String)> {
        Box::pin(async move {
            let read = self.pending.read_only();
            run.assignment(run.now())?;
            tokio::select! {
                res=self.service.execute(self.pending,ws,permit,now,Some(store))=>res,
                e=run.stopped()=>Err(if read{e}else{Error::DeliveryUnknown}),
            }
        })
    }
}
#[cfg(feature = "workflow")]
struct Flow {
    pending: workflow::Pending,
    client: Rc<Client>,
    privacy: Privacy,
    #[cfg(feature = "mcp")]
    service: Option<Connections>,
    #[cfg(feature = "mcp")]
    catalog: Rc<Catalog>,
}
#[cfg(feature = "workflow")]
impl Prepared for Flow {
    fn review(&mut self) -> &mut ServiceReview {
        &mut self.pending.review
    }
    fn execute<'a>(
        self: Box<Self>,
        ws: &'a mut Workspace,
        store: &'a SqlStore,
        permit: &'a Permit,
        run: &'a Run,
        findings: &'a mut Findings,
        now: Clock,
    ) -> LocalFuture<'a, (Status, String)> {
        Box::pin(async move {
            let id = self.pending.plan.id().clone();
            let mut scope = ws.enter_workflow(permit, now)?;
            let mut runner = workflow::Runner {
                store,
                ws: &mut scope,
                client: &self.client,
                privacy: &self.privacy,
                input: workflow::Controller::Child {
                    run,
                    #[cfg(feature = "mcp")]
                    mcp: self.service,
                },
                #[cfg(feature = "mcp")]
                surface: &self.catalog,
            };
            let result = runner.execute(self.pending, permit).await;
            if let Some(summary) = store.workflow(&id)? {
                for item in summary.steps {
                    if let Some(checkpoint) = item.outcome.and_then(|v| v.checkpoint) {
                        let (intent, _) = scope.checkpoint(&checkpoint)?;
                        findings.changed_files.push(intent.path);
                        findings.evidence.push(format!(
                            "Workflow {} step {}, checkpoint {}",
                            id.as_str(),
                            item.intent.number,
                            checkpoint.as_str()
                        ));
                    }
                }
            }
            result
        })
    }
}
