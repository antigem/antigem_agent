use super::*;
use rustix::process;
use std::{
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::{net::UnixStream as Local, process::CommandExt},
    },
    process::{Child, Command, Stdio},
};
use tokio::{io::unix::AsyncFd, net::UnixStream, task::JoinHandle};

pub(super) struct Process {
    child: Child,
    watch: Option<JoinHandle<()>>,
}
impl Drop for Process {
    fn drop(&mut self) {
        if let Some(watch) = self.watch.take() {
            watch.abort()
        }
        // Reap only after signalling the owned group. The leader's PID
        // cannot be recycled until wait returns.
        if let Some(pid) = process::Pid::from_raw(self.child.id() as i32) {
            let _ = process::kill_process_group(pid, process::Signal::KILL);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Process {
    pub(super) fn spawn(l: &Launch) -> Result<(Self, UnixStream)> {
        let (socket, child_io) = Local::pair().map_err(|_| Error::Unavailable)?;
        socket
            .set_nonblocking(true)
            .map_err(|_| Error::Unavailable)?;
        let io = UnixStream::from_std(socket).map_err(|_| Error::Unavailable)?;
        let child = Command::new(format!("/proc/self/fd/{}", l.executable.as_raw_fd()))
            .current_dir(format!("/proc/self/fd/{}", l.directory.as_raw_fd()))
            .env_clear()
            .envs(&l.profile.environment)
            .args(&l.profile.arguments)
            .stdin(Stdio::from(OwnedFd::from(
                child_io.try_clone().map_err(|_| Error::Unavailable)?,
            )))
            .stdout(Stdio::from(OwnedFd::from(child_io)))
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map_err(|_| Error::Unavailable)?;
        Ok((Self { child, watch: None }, io))
    }
    pub(super) fn monitor(&mut self, stop: Stop) -> Result<()> {
        let pid = process::Pid::from_raw(self.child.id() as i32).ok_or(Error::Unavailable)?;
        let fd = process::pidfd_open(pid, process::PidfdFlags::empty())
            .map_err(|_| Error::Unavailable)?;
        let watch = AsyncFd::new(fd).map_err(|_| Error::Unavailable)?;
        self.watch = Some(tokio::task::spawn_local(async move {
            let _ = watch.readable().await;
            stop.cancel()
        }));
        Ok(())
    }
}
