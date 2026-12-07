//! The host side: run a plugin process and talk to it.
//!
//! One reader thread turns the plugin's stdout into frames on a channel, so
//! every wait here has a deadline. A plugin that breaks the protocol, or
//! stays silent past a deadline, is killed.

use std::collections::VecDeque;
use std::fmt;
use std::io;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use crate::frame::{Describe, Error, Frame, VERSION, read_frame, write_frame};

/// How many undelivered draws and events a host holds before it kills a
/// plugin that outruns it.
pub const MAX_PENDING: usize = 4096;

/// The host's deadlines.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// From spawn to the end of the plugin's `Describe`.
    pub hello: Duration,
    /// From a `Call` to its `Reply`.
    pub reply: Duration,
    /// From `Close` to the plugin's exit, before it is killed.
    pub grace: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            hello: Duration::from_secs(5),
            reply: Duration::from_secs(5),
            grace: Duration::from_secs(2),
        }
    }
}

/// Why a plugin could not be run or was stopped.
#[derive(Debug)]
pub enum HostError {
    /// The process could not be started.
    Spawn(io::Error),
    /// A frame was malformed, too large, or the stream failed.
    Frame(Error),
    /// The plugin was silent past a deadline (named).
    Timeout(&'static str),
    /// The plugin broke the protocol (named).
    Protocol(&'static str),
    /// The plugin's output ended.
    Exited,
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Spawn(e) => write!(f, "cannot start the plugin: {e}"),
            Self::Frame(e) => e.fmt(f),
            Self::Timeout(what) => write!(f, "the plugin did not answer in time ({what})"),
            Self::Protocol(what) => write!(f, "the plugin broke the protocol: {what}"),
            Self::Exited => f.write_str("the plugin exited"),
        }
    }
}

impl std::error::Error for HostError {}

impl From<Error> for HostError {
    fn from(e: Error) -> Self {
        Self::Frame(e)
    }
}

/// Something a running plugin did on its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// VT bytes for the block's screen.
    Draw(Vec<u8>),
    /// A raised event.
    Event { name: String, value: String },
    /// The block ends with this code.
    Exit(i32),
}

/// A running plugin.
pub struct Host {
    child: Child,
    stdin: ChildStdin,
    frames: Receiver<Result<Frame, Error>>,
    limits: Limits,
    /// What the plugin said it offers.
    pub describe: Describe,
    next_call: u32,
    pending: VecDeque<Event>,
}

fn valid_type(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

impl Host {
    /// Starts `command` with piped stdio and reads its `Hello` and `Describe`.
    pub fn start(command: &mut Command, limits: Limits) -> Result<Self, HostError> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(HostError::Spawn)?;
        let (Some(stdin), Some(mut stdout)) = (child.stdin.take(), child.stdout.take()) else {
            kill(&mut child);
            return Err(HostError::Protocol("no stdio"));
        };
        let (tx, frames) = mpsc::channel();
        thread::spawn(move || {
            loop {
                match read_frame(&mut stdout) {
                    Ok(Some(frame)) => {
                        if tx.send(Ok(frame)).is_err() {
                            return;
                        }
                    }
                    Ok(None) => return,
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        return;
                    }
                }
            }
        });
        let mut host = Self {
            child,
            stdin,
            frames,
            limits,
            describe: Describe {
                ty: String::new(),
                title: String::new(),
                methods: Vec::new(),
                events: Vec::new(),
            },
            next_call: 0,
            pending: VecDeque::new(),
        };
        host.handshake()?;
        Ok(host)
    }

    fn handshake(&mut self) -> Result<(), HostError> {
        let deadline = Instant::now() + self.limits.hello;
        match self.next(deadline, "hello")? {
            Frame::Hello { sdk, .. } if sdk == VERSION => {}
            Frame::Hello { .. } => return Err(self.fail(HostError::Protocol("SDK version"))),
            _ => return Err(self.fail(HostError::Protocol("Hello first"))),
        }
        match self.next(deadline, "describe")? {
            Frame::Describe(d) if valid_type(&d.ty) => self.describe = d,
            Frame::Describe(_) => return Err(self.fail(HostError::Protocol("type name"))),
            _ => return Err(self.fail(HostError::Protocol("Describe second"))),
        }
        Ok(())
    }

    /// Kills the plugin and returns `error`.
    fn fail(&mut self, error: HostError) -> HostError {
        kill(&mut self.child);
        error
    }

    /// The next frame before `deadline`; any failure kills the plugin.
    fn next(&mut self, deadline: Instant, what: &'static str) -> Result<Frame, HostError> {
        let wait = deadline.saturating_duration_since(Instant::now());
        match self.frames.recv_timeout(wait) {
            Ok(Ok(frame)) => Ok(frame),
            Ok(Err(e)) => Err(self.fail(HostError::Frame(e))),
            Err(RecvTimeoutError::Timeout) => Err(self.fail(HostError::Timeout(what))),
            Err(RecvTimeoutError::Disconnected) => Err(self.fail(HostError::Exited)),
        }
    }

    fn send(&mut self, frame: &Frame) -> Result<(), HostError> {
        write_frame(&mut self.stdin, frame).map_err(|e| self.fail(HostError::Frame(e)))
    }

    fn keep(&mut self, event: Event) -> Result<(), HostError> {
        if self.pending.len() >= MAX_PENDING {
            return Err(self.fail(HostError::Protocol("output outran the host")));
        }
        self.pending.push_back(event);
        Ok(())
    }

    /// The block exists.
    pub fn welcome(&mut self, cols: u16, rows: u16, owner: bool) -> Result<(), HostError> {
        self.send(&Frame::Welcome { cols, rows, owner })
    }

    /// Typing from the block's lease holder.
    pub fn input(&mut self, bytes: &[u8]) -> Result<(), HostError> {
        self.send(&Frame::Input(bytes.to_vec()))
    }

    /// The block's size changed.
    pub fn resize(&mut self, cols: u16, rows: u16) -> Result<(), HostError> {
        self.send(&Frame::Resize { cols, rows })
    }

    /// Calls a described method and waits for its reply. The outer error is
    /// the plugin's failure, the inner one its refusal of the call. A method
    /// the plugin did not describe is refused without being sent.
    pub fn call(
        &mut self,
        method: &str,
        args: &[(String, String)],
    ) -> Result<Result<String, String>, HostError> {
        if !self.describe.methods.iter().any(|m| m.name == method) {
            return Ok(Err(format!(
                "{} has no method `{method}`",
                self.describe.ty
            )));
        }
        let call = self.next_call;
        self.next_call += 1;
        self.send(&Frame::Call {
            call,
            method: method.into(),
            args: args.to_vec(),
        })?;
        let deadline = Instant::now() + self.limits.reply;
        loop {
            match self.next(deadline, "reply")? {
                Frame::Reply { call: id, result } if id == call => return Ok(result),
                Frame::Reply { .. } => {
                    return Err(self.fail(HostError::Protocol("reply to no call")));
                }
                other => self.absorb(other)?,
            }
        }
    }

    /// Files a frame that is not a reply as an [`Event`].
    fn absorb(&mut self, frame: Frame) -> Result<(), HostError> {
        match frame {
            Frame::Draw(bytes) => self.keep(Event::Draw(bytes)),
            Frame::Event { name, value } => self.keep(Event::Event { name, value }),
            Frame::Exit(code) => self.keep(Event::Exit(code)),
            Frame::Unknown(_) => Ok(()),
            _ => Err(self.fail(HostError::Protocol("a host-only frame"))),
        }
    }

    /// The next thing the plugin did, waiting up to `wait`.
    pub fn poll(&mut self, wait: Duration) -> Result<Option<Event>, HostError> {
        if let Some(event) = self.pending.pop_front() {
            return Ok(Some(event));
        }
        match self.frames.recv_timeout(wait) {
            Ok(Ok(frame)) => {
                self.absorb(frame)?;
                Ok(self.pending.pop_front())
            }
            Ok(Err(e)) => Err(self.fail(HostError::Frame(e))),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(HostError::Exited),
        }
    }

    /// Hangs up: `Close`, then the grace period, then a kill.
    pub fn close(mut self) {
        let _ = write_frame(&mut self.stdin, &Frame::Close);
        let deadline = Instant::now() + self.limits.grace;
        while Instant::now() < deadline {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        kill(&mut self.child);
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        kill(&mut self.child);
    }
}

/// Kills and reaps; a process that is already gone is fine.
fn kill(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}
