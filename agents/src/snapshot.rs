//! Build a bounded, reproducible transfer. Only references and this
//! snapshot's digest are retained in the scheduling record.
use super::*;
use antigem_providers::plan::{Source, SourceKind};
use antigem_store::knowledge::Scope;
#[derive(Debug, Default, Serialize)]
pub struct Snapshot {
    pub session: Option<Binding>,
    pub policy_revision: u64,
    pub epoch: u64,
    pub sources: Vec<Source>,
    pub attachments: Vec<ArtifactRef>,
    pub package_generation: Option<u64>,
}
impl Snapshot {
    pub fn read(
        parent: Option<&SqlStore>,
        a: &Assignment,
        r: &Role,
        to: &Destination,
        privacy: &Privacy,
        now: u64,
    ) -> Result<Self> {
        if a.context.is_empty() && r.package.is_none() {
            return Ok(Self::default());
        }
        let store = parent.ok_or(Error::Denied)?;
        let (revision, policy) = store.context_policy()?;
        let epoch = store.memory_epoch()?;
        let mut out = Self {
            session: Some(store.binding().clone()),
            policy_revision: revision,
            epoch,
            ..Self::default()
        };
        let ctx = &a.context;
        if !ctx.messages.is_empty() {
            if !r.history {
                return Err(Error::Denied);
            }
            store.ensure_fresh(now)?;
            store.allow_history_destination(&to.provider, &to.account)?;
            for pos in &ctx.messages {
                let row = store.read_message(*pos, privacy)?;
                if row.call.is_some() || row.truncated {
                    return Err(Error::Denied);
                }
                out.push(
                    SourceKind::History,
                    format!("selected-{pos}"),
                    *pos,
                    format!("Selected {} message {pos}\n{}", row.role, row.excerpt),
                )?;
            }
        }
        if !ctx.memories.is_empty() {
            let p = &policy.memory;
            if !r.memory
                || store.memory_disabled()?
                || ctx.memories.len() > p.count as usize
                || !p.destinations.is_empty() && !p.destinations.contains(&to.provider)
            {
                return Err(Error::Denied);
            }
            let lib = store.library(privacy, now);
            let mut bytes = 0;
            for (id, version) in &ctx.memories {
                let row = lib.get(id)?;
                if row.revision != *version {
                    return Err(Error::RevisionConflict);
                }
                if row.fact.sensitive
                    || row.exclude.contains(&to.provider)
                    || row.fact.scope == Scope::ProjectRole && p.role != a.role
                    || row.fact.scope == Scope::Profile && to.profile != store.binding().profile
                    || matches!(row.fact.scope, Scope::Project | Scope::ProjectRole)
                        && to.workspace != store.binding().workspace
                {
                    return Err(Error::Denied);
                }
                let text = row.visible_text();
                bytes += text.len();
                if bytes > p.tokens as usize * 3 {
                    return Err(Error::Budget);
                }
                out.push(
                    SourceKind::Memory,
                    format!("memory-{}", &digest(id)?[..16]),
                    *version,
                    text,
                )?;
            }
        }
        for item in [&ctx.image, &ctx.mask].into_iter().flatten() {
            let reference = store.artifact(item)?;
            if !r.images || reference.mime != "image/png" {
                return Err(Error::Denied);
            }
            out.attachments.push(reference)
        }
        if let Some(import) = &r.package {
            #[cfg(feature = "packages")]
            {
                use antigem_packages::registry::Library;
                let b = store.binding();
                let library = Library::new(
                    store.db().packages(antigem_store::packages::Scope {
                        actor: store.actor().clone(),
                        host: b.host.clone(),
                        profile: b.profile.clone(),
                        workspace: import.workspace.then(|| b.workspace.clone()),
                    })?,
                    privacy.clone(),
                );
                let ticket = library.ticket(&import.qualified)?;
                if ticket.digest != import.digest {
                    return Err(Error::RevisionConflict);
                }
                let text = library.role(&ticket, &a.role)?;
                out.package_generation = Some(ticket.generation);
                out.push(
                    SourceKind::Project,
                    "selected-role".into(),
                    ticket.generation,
                    text,
                )?;
            }
            #[cfg(not(feature = "packages"))]
            {
                let _ = import;
                return Err(Error::Unsupported);
            }
        }
        store.guard_context(revision, epoch)?;
        Ok(out)
    }
    fn push(&mut self, kind: SourceKind, id: String, revision: u64, text: String) -> Result<()> {
        if text.len()
            + self
                .sources
                .iter()
                .map(|s| s.text.as_ref().map_or(0, String::len))
                .sum::<usize>()
            > 65536
        {
            return Err(Error::TooLarge);
        }
        self.sources.push(Source {
            id,
            kind,
            enabled: true,
            required: true,
            revision,
            text: Some(text),
        });
        Ok(())
    }
}
