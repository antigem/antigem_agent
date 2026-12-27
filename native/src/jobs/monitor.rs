use super::*;
use rustix::fs::{self, OFlags as O};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    process::{self, Pid, Signal},
};
use std::{
    io::{self, Read},
    os::fd::AsFd,
    process::Child,
};

/// Keep the leader unreaped until group termination. Its process group ID
/// cannot be reused by a different job during this interval.
pub(super) struct Running {
    child: Child,
    pid: Pid,
    reaped: bool,
}
impl Running {
    fn kill(&mut self) {
        let _ = process::kill_process_group(self.pid, Signal::KILL);
        let _ = self.child.kill();
    }
}
impl Drop for Running {
    fn drop(&mut self) {
        if !self.reaped {
            self.kill();
            let _ = self.child.wait();
        }
    }
}
pub(super) fn spawn(command: &mut Command) -> Result<Running> {
    let mut child = command.spawn().map_err(|_| Error::Unavailable)?;
    let Some(pid) = Pid::from_raw(child.id() as i32) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(Error::DeliveryUnknown);
    };
    Ok(Running {
        child,
        pid,
        reaped: false,
    })
}
fn nonblocking(fd: &impl AsFd) -> Result<()> {
    let flags = fs::fcntl_getfl(fd).map_err(|_| Error::Unavailable)?;
    fs::fcntl_setfl(fd, flags | O::NONBLOCK).map_err(|_| Error::Unavailable)
}
struct Stream {
    bytes: Vec<u8>,
    truncated: bool,
    closed: bool,
}
impl Stream {
    fn new() -> Self {
        Self {
            bytes: vec![],
            truncated: false,
            closed: false,
        }
    }
    fn drain(&mut self, pipe: &mut impl Read, cap: usize) -> Result<()> {
        let mut block = [0u8; 8192];
        // Bound each drain so a continuous producer cannot starve stop or timeout.
        for _ in 0..16 {
            match pipe.read(&mut block) {
                Ok(0) => {
                    self.closed = true;
                    break;
                }
                Ok(n) => {
                    let amount = cap.saturating_sub(self.bytes.len()).min(n);
                    self.bytes.extend_from_slice(&block[..amount]);
                    self.truncated |= n > amount;
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(Error::Unavailable),
            }
        }
        Ok(())
    }
    fn safe(&self, privacy: &Privacy) -> String {
        let mut bytes = &self.bytes[..];
        if self.truncated || !self.closed {
            let stop = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
            bytes = &bytes[..stop];
        }
        std::str::from_utf8(bytes)
            .map(|s| privacy.clean(s))
            .unwrap_or_else(|_| "[non-text output withheld]".into())
    }
}
pub(super) fn run(
    mut proc: Running,
    stop: UnixStream,
    timeout: Duration,
    start: Instant,
    cap: usize,
    privacy: Option<Privacy>,
) -> Result<(State, Option<i32>, String, bool)> {
    let handle = process::pidfd_open(proc.pid, process::PidfdFlags::empty())
        .map_err(|_| Error::Unavailable)?;
    let mut stdout = proc.child.stdout.take().ok_or(Error::Unavailable)?;
    let mut stderr = proc.child.stderr.take().ok_or(Error::Unavailable)?;
    nonblocking(&stdout)?;
    nonblocking(&stderr)?;
    let mut out = Stream::new();
    let mut err = Stream::new();
    let state = loop {
        let remaining = timeout.saturating_sub(start.elapsed());
        if remaining.is_zero() {
            break State::TimedOut;
        }
        let mut fds = vec![
            PollFd::new(&stop, PollFlags::IN),
            PollFd::new(&handle, PollFlags::IN),
        ];
        if !out.closed {
            fds.push(PollFd::new(&stdout, PollFlags::IN));
        }
        if !err.closed {
            fds.push(PollFd::new(&stderr, PollFlags::IN));
        }
        match poll(
            &mut fds,
            Some(&Timespec::try_from(remaining).map_err(|_| Error::Budget)?),
        ) {
            Err(rustix::io::Errno::INTR) => continue,
            Err(_) => return Err(Error::Unavailable),
            Ok(0) => break State::TimedOut,
            Ok(_) => {}
        }
        if !fds[0].revents().is_empty() {
            break State::Cancelled;
        }
        if !fds[1].revents().is_empty() {
            break State::Exited;
        }
        drop(fds);
        out.drain(&mut stdout, cap / 2)?;
        err.drain(&mut stderr, cap / 2)?;
    };
    proc.kill();
    let code = proc
        .child
        .wait()
        .map_err(|_| Error::DeliveryUnknown)?
        .code();
    proc.reaped = true;
    out.drain(&mut stdout, cap / 2)?;
    err.drain(&mut stderr, cap / 2)?;
    if state != State::Exited || code.is_none() {
        out.truncated = true;
        err.truncated = true;
    }
    let Some(privacy) = privacy else {
        return Ok((state, code, "[output withheld]".into(), true));
    };
    let mut text = out.safe(&privacy);
    let error = err.safe(&privacy);
    if !error.is_empty() {
        text.push_str("\n[stderr]\n");
        text.push_str(&error);
    }
    let mut truncated = out.truncated || err.truncated || !out.closed || !err.closed;
    if text.len() > cap {
        let mut end = cap;
        while !text.is_char_boundary(end) {
            end -= 1
        }
        text.truncate(end);
        truncated = true;
    }
    text.shrink_to_fit();
    Ok((state, code, text, truncated))
}
