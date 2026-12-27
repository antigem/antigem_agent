use super::*;
use crate::jobs::{Availability, Launch, Supervisor};
use crate::policy::GitArgs;
use rustix::fs::OFlags as O;
use sha2::{Digest, Sha256};
use std::io::Read;

pub(super) fn available() -> crate::policy::Capabilities {
    Availability::detect().capabilities()
}
pub(super) fn add_tools(map: &mut BTreeMap<String, Value>, policy: &crate::policy::Policy) {
    if policy.programs.is_empty() && policy.git.is_none() {
        return;
    }
    let mut add = |name: &str, description: &str, properties: Value, required: &[&str]| {
        map.insert(name.into(),json!({"name":name,"description":description,"parameters":{
            "type":"object","properties":properties,"required":required,"additionalProperties":false}}));
    };
    let s = json!({"type":"string"});
    if !policy.programs.is_empty() {
        add(
            "run_process",
            "Propose one allowlisted argv and wait for approval. Returns a job ID, not an exit status.",
            json!({
            "program":{"type":"string","enum":policy.programs.keys().collect::<Vec<_>>()},
            "args":{"type":"array","items":s},"environment":{"type":"array","items":s},
            "timeout_ms":{"type":"integer","minimum":1,"maximum":policy.job_timeout_ms}}),
            &["program", "args"],
        );
    }
    if policy.git.is_some() {
        add(
            "git",
            "Propose a guarded Git operation. Diff, blame, stage and unstage require a relative file path.",
            json!({
            "operation":{"enum":["status","log","diff","blame","stage","unstage"]},"path":s}),
            &["operation"],
        );
    }
    add(
        "job_status",
        "Inspect this session's job state.",
        json!({"id":s}),
        &["id"],
    );
    add(
        "read_output",
        "Read a bounded byte range of filtered output after exit.",
        json!({"id":s,"offset":{"type":"integer","minimum":0},"limit":{"type":"integer","minimum":1,"maximum":16384}}),
        &["id"],
    );
    if policy.manual_stop {
        add(
            "stop_job",
            "Request termination of one approved job.",
            json!({"id":s}),
            &["id"],
        );
    }
}
fn git_revision(root: &Root, call: &Call) -> Result<String> {
    let args: GitArgs =
        serde_json::from_value(call.arguments.clone()).map_err(|_| Error::InvalidMessage)?;
    let git = root::open(&root.dir, ".git", O::RDONLY | O::DIRECTORY)?;
    let mut hash = Sha256::new();
    hash.update(root::root_id(&git)?);
    for name in ["HEAD", "config", "index"] {
        if name == "index"
            && matches!(
                rustix::fs::statat(&git, name, rustix::fs::AtFlags::SYMLINK_NOFOLLOW),
                Err(rustix::io::Errno::NOENT)
            )
        {
            continue;
        }
        let file = root::open(&git, name, O::RDONLY)?;
        if !file.metadata().map_err(|_| Error::Storage)?.is_file() {
            return Err(Error::Denied);
        }
        let mut buffer = [0; 8192];
        let mut remaining = 16 << 20;
        let mut file = file;
        loop {
            let n = file.read(&mut buffer).map_err(|_| Error::Storage)?;
            if n == 0 {
                break;
            }
            if n > remaining {
                return Err(Error::TooLarge);
            }
            remaining -= n;
            hash.update(&buffer[..n]);
        }
    }
    if let Some(path) = args.path {
        hash.update(root.read(&path)?.revision);
    }
    Ok(format!("{:x}", hash.finalize()))
}
impl Workspace {
    pub(super) fn propose_job(&self, call: &Call) -> Result<Launch> {
        if !self.can_edit() {
            return Err(Error::Denied);
        }
        self.root.recheck()?;
        let revision = if call.name == "git" {
            Some(git_revision(&self.root, call)?)
        } else {
            None
        };
        let plan = Launch::prepare(call, self.gate.policy(), revision)?;
        if self.jobs.active() > 0 && (self.exclusive || plan.exclusive()) {
            return Err(Error::Busy);
        }
        Ok(plan)
    }
    pub(super) fn execute_job(
        &mut self,
        launch: Launch,
        call: &Call,
        permit: &Permit,
        clock: &impl Fn() -> Clock,
    ) -> Result<Value> {
        self.root.recheck()?;
        if !self.can_edit() {
            return Err(Error::Denied);
        }
        if launch.git() && launch.revision() != Some(git_revision(&self.root, call)?.as_str()) {
            return Err(Error::RevisionConflict);
        }
        if self.jobs.active() > 0 && (self.exclusive || launch.exclusive()) {
            return Err(Error::Busy);
        }
        self.exclusive = launch.exclusive();
        let lock = self.root.lock(self.exclusive)?;
        let command = launch.prepare_command(&self.root.dir)?;
        self.root.recheck()?;
        if !permit.approved(clock()) || self.cancel.load(Ordering::Acquire) {
            return Err(Error::Expired);
        }
        let journal = self.journal.clone().ok_or(Error::Storage)?;
        let actor = self.actor.clone();
        let binding = self.binding.clone();
        let effect = permit.effect().clone();
        let call_id = call.id.clone();
        let record = move |status: &crate::jobs::Summary| -> Result<()> {
            let _keep_lock = &lock;
            let ext = if status.state == crate::jobs::State::Running {
                "start"
            } else {
                "finish"
            };
            journal.save(
                &format!("{}.{ext}", status.id.as_str()),
                &JobRecord {
                    actor: actor.clone(),
                    binding: binding.clone(),
                    effect: effect.clone(),
                    call: call_id.clone(),
                    summary: status.clone(),
                },
            )
        };
        let result = self.jobs.start(
            launch,
            command,
            &self.principal(),
            self.gate.job_privacy(&self.principal(), call)?,
            self.gate.policy().job_slots,
            record,
        )?;
        Ok(json!(result))
    }
    pub fn jobs(&self) -> &Supervisor {
        &self.jobs
    }
    pub fn shutdown_jobs(&mut self) -> Vec<crate::jobs::Summary> {
        self.jobs.shutdown()
    }
}

#[derive(serde::Serialize, Deserialize)]
struct JobRecord {
    actor: ActorId,
    binding: Binding,
    effect: EffectId,
    call: CallId,
    summary: crate::jobs::Summary,
}
pub fn job_receipt(
    private: &Path,
    actor: &ActorId,
    binding: &Binding,
    id: &RequestId,
) -> Result<crate::jobs::Summary> {
    let dir = private_dir(private)?;
    let key = id.as_str().strip_prefix("job-").ok_or(Error::InvalidId)?;
    if key.len() != 32 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Error::InvalidId);
    }
    let load = |extension: &str| -> Result<JobRecord> {
        let file = root::open(&dir, &format!("{}.{extension}", id.as_str()), O::RDONLY)?;
        let record: JobRecord =
            serde_json::from_reader(file.take(8192)).map_err(|_| Error::Storage)?;
        let mut original = binding.clone();
        original.owner_generation = record.binding.owner_generation;
        if actor != &record.actor
            || original != record.binding
            || original.owner_generation > binding.owner_generation
            || &record.summary.id != id
        {
            return Err(Error::Denied);
        }
        Ok(record)
    };
    let mut start = load("start")?;
    if let Ok(done) = load("finish") {
        if done.call != start.call || done.effect != start.effect {
            return Err(Error::Storage);
        }
        return Ok(done.summary);
    }
    start.summary.state = crate::jobs::State::Unknown;
    Ok(start.summary)
}
