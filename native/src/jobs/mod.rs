//! Direct, digest-pinned programs in a fixed directory. No shell parsing.
//! One blocking poll worker per live job, no worker when jobs are disabled.
mod monitor;
use crate::policy::{Capabilities, GitArgs, Isolation, Policy, Principal, ProcessArgs, Program};
use antigem_contract::*;
use antigem_engine::{
    Call,
    budget::{Budget, Kind, Lease},
};
use antigem_providers::privacy::Privacy;
use rustix::fs::{self, Mode, OFlags as O, ResolveFlags as R};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, VecDeque},
    fs::File,
    io::Write,
    os::{
        fd::AsRawFd,
        unix::{fs::MetadataExt, net::UnixStream, process::CommandExt},
    },
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread::JoinHandle,
    time::{Duration, Instant},
};

#[derive(Debug, Serialize)]
pub struct Availability {
    pub pidfd: bool,
    pub namespace_wrapper: bool,
    pub user_namespaces: bool,
    pub network_grant: bool,
    pub pty: bool,
    pub shell: bool,
    pub external_hooks: bool,
}
impl Availability {
    pub fn detect() -> Self {
        let namespace_wrapper = std::fs::symlink_metadata("/usr/bin/bwrap").is_ok_and(|m| {
            m.is_file() && m.uid() == 0 && m.mode() & 0o6022 == 0 && m.mode() & 0o111 != 0
        });
        let user_namespaces = std::fs::read_to_string("/proc/sys/user/max_user_namespaces")
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .is_some_and(|v| v > 0)
            && !std::fs::read_to_string("/proc/sys/kernel/unprivileged_userns_clone")
                .is_ok_and(|v| v.trim() == "0");
        Self {
            pidfd: rustix::process::pidfd_open(
                rustix::process::getpid(),
                rustix::process::PidfdFlags::empty(),
            )
            .is_ok(),
            namespace_wrapper,
            user_namespaces,
            network_grant: false,
            pty: false,
            shell: false,
            external_hooks: false,
        }
    }
    pub fn capabilities(&self) -> Capabilities {
        Capabilities {
            process: self.pidfd,
            sandbox: self.pidfd && self.namespace_wrapper && self.user_namespaces,
            git: self.pidfd,
        }
    }
}
fn executable(path: &str) -> Result<File> {
    if !Path::new(path).is_absolute() {
        return Err(Error::Denied);
    }
    let file = File::from(
        fs::openat2(
            fs::CWD,
            path,
            O::RDONLY | O::NONBLOCK | O::CLOEXEC,
            Mode::empty(),
            R::NO_SYMLINKS | R::NO_MAGICLINKS,
        )
        .map_err(|_| Error::Unavailable)?,
    );
    let m = file.metadata().map_err(|_| Error::Storage)?;
    if !m.is_file()
        || m.mode() & 0o6022 != 0
        || m.mode() & 0o111 == 0
        || m.len() > 256 << 20
        || !(m.uid() == 0 || m.uid() == rustix::process::geteuid().as_raw())
    {
        return Err(Error::Denied);
    }
    Ok(file)
}
fn hash(file: &File) -> Result<String> {
    use std::os::unix::fs::FileExt;
    let mut digest = Sha256::new();
    let mut buffer = [0u8; 32768];
    let mut offset = 0u64;
    loop {
        let n = file
            .read_at(&mut buffer, offset)
            .map_err(|_| Error::Storage)?;
        if offset == 0 && !buffer[..n].starts_with(b"\x7fELF") {
            return Err(Error::Denied);
        }
        if n == 0 {
            break;
        }
        digest.update(&buffer[..n]);
        offset += n as u64;
        if offset > 256 << 20 {
            return Err(Error::TooLarge);
        }
    }
    Ok(format!("{:x}", digest.finalize()))
}
pub fn program_digest(path: &str) -> Result<String> {
    hash(&executable(path)?)
}
fn git_args(op: &GitArgs) -> Result<Vec<String>> {
    let mut args = [
        "--no-pager",
        "--no-optional-locks",
        "--literal-pathspecs",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.untrackedCache=false",
    ]
    .map(str::to_string)
    .to_vec();
    let suffix: &[&str] = match op.operation.as_str() {
        "status" if op.path.is_none() => &[
            "status",
            "--porcelain=v1",
            "--untracked-files=no",
            "--ignore-submodules=all",
        ],
        "log" if op.path.is_none() => &["log", "-n", "20", "--format=%h %s", "--no-show-signature"],
        "diff" if op.path.is_some() => &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=all",
            "--",
        ],
        "blame" if op.path.is_some() => &["blame", "--no-textconv", "--"],
        "stage" if op.path.is_some() => &["add", "--"],
        "unstage" if op.path.is_some() => &["restore", "--staged", "--"],
        _ => return Err(Error::Denied),
    };
    args.extend(suffix.iter().map(|v| v.to_string()));
    if let Some(path) = &op.path {
        crate::workspace::check_path(path)?;
        args.push(path.clone())
    }
    Ok(args)
}
pub struct Launch {
    program: Program,
    file: File,
    args: Vec<String>,
    env: BTreeMap<String, String>,
    timeout: Duration,
    git: bool,
    revision: Option<String>,
}
impl Launch {
    pub(crate) fn prepare(call: &Call, policy: &Policy, revision: Option<String>) -> Result<Self> {
        let (program, args, env, ms, git) = match call.name.as_str() {
            "run_process" => {
                let a: ProcessArgs = serde_json::from_value(call.arguments.clone())
                    .map_err(|_| Error::InvalidMessage)?;
                let program = policy.programs.get(&a.program).ok_or(Error::Denied)?;
                if !program.arguments.contains(&a.args) {
                    return Err(Error::Denied);
                }
                let mut env = BTreeMap::new();
                for name in &a.environment {
                    env.insert(
                        name.clone(),
                        program.environment.get(name).ok_or(Error::Denied)?.clone(),
                    );
                }
                (
                    program,
                    a.args,
                    env,
                    a.timeout_ms.unwrap_or(policy.job_timeout_ms),
                    false,
                )
            }
            "git" => {
                let proposal: GitArgs = serde_json::from_value(call.arguments.clone())
                    .map_err(|_| Error::InvalidMessage)?;
                let program = policy.git.as_ref().ok_or(Error::Denied)?;
                if program.isolation != Isolation::TrustedProcess
                    || program.executable != "/usr/bin/git"
                    || !program
                        .arguments
                        .contains(&vec![proposal.operation.clone()])
                    || program.read_only
                        && matches!(proposal.operation.as_str(), "stage" | "unstage")
                {
                    return Err(Error::Denied);
                }
                (
                    program,
                    git_args(&proposal)?,
                    BTreeMap::new(),
                    policy.job_timeout_ms,
                    true,
                )
            }
            _ => return Err(Error::Unsupported),
        };
        if ms == 0 || ms > policy.job_timeout_ms {
            return Err(Error::Denied);
        }
        if program.isolation == Isolation::Required
            && (!program.executable.starts_with("/usr/bin/")
                || !Availability::detect().capabilities().sandbox)
        {
            return Err(Error::Unsupported);
        }
        let file = executable(&program.executable)?;
        if hash(&file)? != program.sha256 {
            return Err(Error::RevisionConflict);
        }
        Ok(Self {
            program: program.clone(),
            file,
            args,
            env,
            timeout: Duration::from_millis(ms),
            git,
            revision,
        })
    }
    pub(crate) fn prepare_command(&self, dir: &File) -> Result<Command> {
        self.command(dir)
    }
    pub fn revision(&self) -> Option<&str> {
        self.revision.as_deref()
    }
    pub fn exclusive(&self) -> bool {
        self.program.isolation == Isolation::TrustedProcess && (self.git || !self.program.read_only)
    }
    pub fn git(&self) -> bool {
        self.git
    }
    pub fn preview(&self) -> Value {
        json!({"executable":self.program.executable,"sha256":self.program.sha256,"argv":self.args,
        "environment_names":self.env.keys().collect::<Vec<_>>(),"timeout_ms":self.timeout.as_millis(),
        "isolation":self.program.isolation,"revision":self.revision,
        "access":match self.program.isolation{
             Isolation::TrustedProcess=>"Opaque executable with account-level filesystem and network access. Repository configuration can run code.",
             Isolation::Required=>"Isolated namespaces, empty temporary workspace, read-only system binaries and no host network.",
        }})
    }
    fn command(&self, dir: &File) -> Result<Command> {
        let current = executable(&self.program.executable)?;
        let a = current.metadata().map_err(|_| Error::Unavailable)?;
        let b = self.file.metadata().map_err(|_| Error::Unavailable)?;
        if (a.dev(), a.ino()) != (b.dev(), b.ino()) || hash(&current)? != self.program.sha256 {
            return Err(Error::RevisionConflict);
        }
        let mut cmd = match self.program.isolation {
            Isolation::TrustedProcess => {
                let mut cmd = Command::new(format!("/proc/self/fd/{}", self.file.as_raw_fd()));
                cmd.current_dir(format!("/proc/self/fd/{}", dir.as_raw_fd()));
                cmd
            }
            Isolation::Required => {
                if !Availability::detect().capabilities().sandbox {
                    return Err(Error::Unsupported);
                }
                let mut cmd = Command::new("/usr/bin/bwrap");
                cmd.args([
                    "--unshare-all",
                    "--die-with-parent",
                    "--new-session",
                    "--disable-userns",
                    "--cap-drop",
                    "ALL",
                    "--ro-bind",
                    "/usr",
                    "/usr",
                    "--symlink",
                    "usr/bin",
                    "/bin",
                    "--symlink",
                    "usr/lib",
                    "/lib",
                    "--symlink",
                    "usr/lib",
                    "/lib64",
                    "--proc",
                    "/proc",
                    "--dev",
                    "/dev",
                    "--tmpfs",
                    "/tmp",
                    "--dir",
                    "/workspace",
                    "--chdir",
                    "/workspace",
                    "--",
                ])
                .arg(&self.program.executable);
                cmd
            }
        };
        cmd.args(&self.args)
            .env_clear()
            .env("PATH", "/usr/bin")
            .envs(&self.env)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        if self.git {
            cmd.env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_TERMINAL_PROMPT", "0")
                .env("GIT_ALLOW_PROTOCOL", "");
        }
        Ok(cmd)
    }
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum State {
    Running,
    Exited,
    Cancelled,
    TimedOut,
    Unknown,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Summary {
    pub id: RequestId,
    pub state: State,
    pub code: Option<i32>,
    pub bytes: u64,
    pub truncated: bool,
    pub duration_ms: u64,
}
struct Record {
    summary: Summary,
    output: String,
    _lease: Lease,
}
struct Job {
    owner: Principal,
    stop: UnixStream,
    data: Arc<Mutex<Record>>,
    thread: Option<JoinHandle<()>>,
}
impl Job {
    fn signal(&self) {
        let _ = (&self.stop).write_all(b"x");
    }
    fn join(&mut self) {
        if let Some(worker) = self.thread.take() {
            let _ = worker.join();
        }
    }
    fn summary(&self) -> Summary {
        self.data
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .summary
            .clone()
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.signal();
        self.join()
    }
}
#[derive(Default)]
pub struct Supervisor {
    entries: VecDeque<Job>,
}
impl Supervisor {
    pub fn list(&self, who: &Principal) -> Vec<Summary> {
        self.entries
            .iter()
            .filter(|j| &j.owner == who)
            .map(Job::summary)
            .collect()
    }
    pub fn active(&self) -> usize {
        self.entries
            .iter()
            .filter(|j| j.summary().state == State::Running)
            .count()
    }
    pub(crate) fn start(
        &mut self,
        plan: Launch,
        mut command: Command,
        who: &Principal,
        privacy: Option<Privacy>,
        slots: usize,
        record: impl Fn(&Summary) -> Result<()> + Send + 'static,
    ) -> Result<Summary> {
        if self.active() >= slots {
            return Err(Error::Busy);
        }
        while self.entries.len() >= slots * 2 {
            let index = self
                .entries
                .iter()
                .position(|j| j.summary().state != State::Running)
                .ok_or(Error::Busy)?;
            self.entries.remove(index);
        }
        let mut key = [0u8; 16];
        getrandom::fill(&mut key).map_err(|_| Error::Unavailable)?;
        let id = RequestId::new(format!("job-{:032x}", u128::from_be_bytes(key)))?;
        let pool = Budget::process();
        let cap = pool.policy().tools.job_buffer_kib * 1024;
        let lease = loop {
            match pool.reserve(Kind::Job, Some(&who.binding.session_id), cap) {
                Ok(lease) => break lease,
                Err(Error::Budget) => {
                    let i = self
                        .entries
                        .iter()
                        .position(|j| j.summary().state != State::Running)
                        .ok_or(Error::Budget)?;
                    self.entries.remove(i);
                    pool.evicted();
                }
                Err(e) => return Err(e),
            }
        };
        let transient = pool.reserve(
            Kind::Tool,
            Some(&who.binding.session_id),
            cap * 3 + 512 * 1024,
        )?;
        let (stop, listener) = UnixStream::pair().map_err(|_| Error::Unavailable)?;
        stop.set_nonblocking(true).map_err(|_| Error::Unavailable)?;

        let summary = Summary {
            id,
            state: State::Running,
            code: None,
            bytes: 0,
            truncated: false,
            duration_ms: 0,
        };
        record(&summary)?;
        let start = Instant::now();
        let child = match monitor::spawn(&mut command) {
            Ok(c) => c,
            Err(error) => {
                let mut failed = summary;
                failed.state = State::Unknown;
                record(&failed)?;
                return Err(error);
            }
        };
        let data = Arc::new(Mutex::new(Record {
            summary: summary.clone(),
            output: String::new(),
            _lease: lease,
        }));
        let task = data.clone();
        let persist = record;
        let worker = std::thread::Builder::new()
            .name("antigem-job".into())
            .stack_size(512 << 10)
            .spawn(move || {
                let _lease = transient;
                let result =
                    monitor::run(child, listener, plan.timeout, start, cap as usize, privacy);
                let mut record = task.lock().unwrap_or_else(|e| e.into_inner());
                record.summary.duration_ms = start.elapsed().as_millis() as u64;
                match result {
                    Ok((state, code, output, truncated)) => {
                        record.summary.state = state;
                        record.summary.code = code;
                        record.summary.bytes = output.len() as u64;
                        record.summary.truncated = truncated;
                        record.output = output;
                    }
                    Err(_) => record.summary.state = State::Unknown,
                }
                if persist(&record.summary).is_err() {
                    record.summary.state = State::Unknown
                }
            })
            .map_err(|_| Error::DeliveryUnknown)?;
        self.entries.push_back(Job {
            owner: who.clone(),
            stop,
            data,
            thread: Some(worker),
        });
        Ok(summary)
    }
    fn find(&self, who: &Principal, id: &RequestId) -> Result<&Job> {
        self.entries
            .iter()
            .find(|j| &j.owner == who && j.summary().id == *id)
            .ok_or(Error::Denied)
    }
    pub fn status(&self, who: &Principal, id: &RequestId) -> Result<Summary> {
        Ok(self.find(who, id)?.summary())
    }
    pub fn cancel(&self, who: &Principal, id: &RequestId) -> Result<()> {
        self.find(who, id)?.signal();
        Ok(())
    }
    pub fn output(
        &self,
        who: &Principal,
        id: &RequestId,
        offset: usize,
        max: usize,
    ) -> Result<Value> {
        let job = self.find(who, id)?;
        let lock = job.data.lock().map_err(|_| Error::Unavailable)?;
        if lock.summary.state == State::Running {
            return Err(Error::Busy);
        }
        if max == 0 || max > 16384 || !lock.output.is_char_boundary(offset) {
            return Err(Error::InvalidMessage);
        }
        let mut end = offset.saturating_add(max).min(lock.output.len());
        while end > offset && !lock.output.is_char_boundary(end) {
            end -= 1
        }
        if end == offset && offset < lock.output.len() {
            return Err(Error::TooLarge);
        }
        Ok(
            json!({"summary":lock.summary,"content":&lock.output[offset..end],"next":(end<lock.output.len()).then_some(end)}),
        )
    }
    pub fn shutdown(&mut self) -> Vec<Summary> {
        for job in &self.entries {
            job.signal();
        }
        for job in &mut self.entries {
            job.join();
        }
        self.entries.iter().map(Job::summary).collect()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct JobArgs {
    pub id: RequestId,
    pub offset: Option<usize>,
    pub limit: Option<usize>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_git_never_interprets_revision_syntax() {
        for operation in ["status", "log", "stage", "unstage", "diff", "blame"] {
            let path = (!matches!(operation, "status" | "log")).then(|| "src/file".into());
            let argv = git_args(&GitArgs {
                operation: operation.into(),
                path: path.clone(),
            })
            .unwrap();
            assert!(argv.iter().any(|s| s == "--literal-pathspecs"));
            if let Some(path) = path {
                assert!(argv.ends_with(&["--".into(), path]))
            }
        }
        for operation in [
            "clean", "reset", "push", "commit", "fetch", "rebase", "-c", "checkout",
        ] {
            assert!(
                git_args(&GitArgs {
                    operation: operation.into(),
                    path: None
                })
                .is_err()
            );
        }
        for path in [
            "../outside",
            ":(top)*",
            ".git/config",
            "/",
            "private/data",
            ".env",
        ] {
            assert!(
                git_args(&GitArgs {
                    operation: "stage".into(),
                    path: Some(path.into())
                })
                .is_err()
            );
        }
    }
}
