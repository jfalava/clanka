//! The app's end of `clanka rpc`: requests written to a child's stdin, one
//! line each, and what comes back on its stdout read by a thread of its own,
//! which hands each message to the UI thread over a channel and wakes it. The
//! same client runs over this Mac's `clanka rpc` and over `ssh`, and in tests
//! over in-process pipes.
//!
//! Each request gets a number and an entry in the pending table, which keeps
//! what the answer is for and the last `$/progress` about it. An answer
//! nobody waits for any more (an abandoned request) is dropped.

use clanka_protocol::{CANCEL, Cancel, Message, Method, PROGRESS, Progress, RpcError};
use rune::Waker;
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

/// How many of the last stderr lines are kept to explain a failure.
const STDERR_LINES: usize = 12;

/// What the reader thread hands over.
enum Incoming {
    Message(Message),
    Ended(Ended),
}

/// How a connection ended: the child's exit status when there was a child, and
/// the last lines it wrote to stderr.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ended {
    pub status: Option<i32>,
    pub stderr: Vec<String>,
}

impl Ended {
    /// The ending in a sentence or two, with stderr's last lines when there are any.
    pub fn describe(&self) -> String {
        let mut why = match self.status {
            Some(code) => format!("clanka rpc ended with exit status {code}."),
            None => "The connection closed.".to_owned(),
        };
        if !self.stderr.is_empty() {
            why.push('\n');
            why.push_str(&self.stderr.join("\n"));
        }
        why
    }

    /// Whether the far end has no `clanka rpc`: no clanka on its PATH (exit
    /// 127, the shell's "command not found"), or a clanka from before the app,
    /// whose argument parser does not know the subcommand.
    pub fn without_rpc(&self) -> bool {
        self.status == Some(127)
            || self.stderr.iter().any(|line| {
                let line = line.to_lowercase();
                line.contains("unrecognized subcommand")
                    || line.contains("command not found")
                    || line.contains("clanka: not found")
            })
    }
}

/// A request still waiting for its answer.
pub struct Pending<P> {
    pub purpose: P,
    /// The last `$/progress` about it, with how far it is when it says.
    pub progress: Option<Progress>,
}

/// Something the UI thread has to act on.
pub enum Event<P> {
    Answer {
        id: u64,
        purpose: P,
        outcome: Result<Value, RpcError>,
    },
    /// The other end went away. Every request that was pending has been
    /// answered with an error just before.
    Closed(Ended),
}

pub struct Client<P> {
    input: Option<Box<dyn Write + Send>>,
    incoming: Receiver<Incoming>,
    next: u64,
    pending: HashMap<u64, Pending<P>>,
    closed: bool,
}

fn keep(tail: &Mutex<VecDeque<String>>, line: String) {
    let mut tail = tail.lock().unwrap_or_else(PoisonError::into_inner);
    if tail.len() == STDERR_LINES {
        tail.pop_front();
    }
    tail.push_back(line);
}

impl<P> Client<P> {
    /// Starts `command` with piped stdin, stdout and stderr.
    pub fn spawn(mut command: Command, wake: Waker) -> Result<Self, String> {
        let program = command.get_program().to_string_lossy().into_owned();
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .map_err(|e| format!("Could not start {program}: {e}"))?;
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(format!("{program} started without its pipes"));
        };
        let tail: Arc<Mutex<VecDeque<String>>> = Arc::default();
        let errors = {
            let tail = tail.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(stderr).lines() {
                    let Ok(line) = line else { break };
                    if !line.trim().is_empty() {
                        keep(&tail, line);
                    }
                }
            })
        };
        Ok(Self::start(
            stdout,
            stdin,
            tail,
            Some((child, errors)),
            wake,
        ))
    }

    /// A client over a reader and a writer that are not a child's: in tests,
    /// a fake server on in-process pipes.
    pub fn over(
        output: impl Read + Send + 'static,
        input: impl Write + Send + 'static,
        wake: Waker,
    ) -> Self {
        Self::start(output, input, Arc::default(), None, wake)
    }

    fn start(
        output: impl Read + Send + 'static,
        input: impl Write + Send + 'static,
        tail: Arc<Mutex<VecDeque<String>>>,
        child: Option<(Child, JoinHandle<()>)>,
        wake: Waker,
    ) -> Self {
        let (send, incoming) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else { break };
                if line.trim().is_empty() {
                    continue;
                }
                match Message::decode(&line) {
                    Ok(message) => {
                        if send.send(Incoming::Message(message)).is_err() {
                            return;
                        }
                        wake();
                    }
                    // stdout carries only the protocol, but a remote shell's
                    // startup files may print to it. Kept as noise to explain
                    // a failure, not one itself.
                    Err(_) => keep(&tail, format!("stdout: {line}")),
                }
            }
            // stdout ended, so the process is ending: wait for it, so the
            // reason given has its exit status and every line of stderr.
            let status = child.and_then(|(mut child, errors)| {
                let _ = errors.join();
                child.wait().ok().as_ref().and_then(ExitStatus::code)
            });
            let stderr = tail
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .cloned()
                .collect();
            let _ = send.send(Incoming::Ended(Ended { status, stderr }));
            wake();
        });
        Self {
            input: Some(Box::new(input)),
            incoming,
            next: 0,
            pending: HashMap::new(),
            closed: false,
        }
    }

    fn write(&mut self, message: &Message) {
        if let Some(input) = &mut self.input
            && writeln!(input, "{}", message.encode())
                .and_then(|()| input.flush())
                .is_err()
        {
            // The other end is gone; the reader sees stdout end and says why.
            self.input = None;
        }
    }

    /// Sends a request for `M` and returns its ID.
    pub fn send<M: Method>(&mut self, params: &M::Params, purpose: P) -> u64 {
        self.next += 1;
        let id = self.next;
        self.pending.insert(
            id,
            Pending {
                purpose,
                progress: None,
            },
        );
        self.write(&Message::request::<M>(id, params));
        id
    }

    /// Asks the server to stop a request. Its answer still comes, as the
    /// result when it had already changed something, else as cancelled.
    pub fn cancel(&mut self, id: u64) {
        if self.pending.contains_key(&id) {
            let params = serde_json::to_value(Cancel { id: id.into() }).expect("cancel serializes");
            self.write(&Message::Notification {
                method: CANCEL.into(),
                params,
            });
        }
    }

    /// Cancels a request that something newer replaced, and forgets it: its
    /// answer, if one comes, is dropped.
    pub fn abandon(&mut self, id: u64) {
        self.cancel(id);
        self.pending.remove(&id);
    }

    pub fn pending(&self, id: u64) -> Option<&Pending<P>> {
        self.pending.get(&id)
    }

    pub fn all_pending(&self) -> impl Iterator<Item = (u64, &Pending<P>)> {
        self.pending.iter().map(|(id, pending)| (*id, pending))
    }

    /// Takes what arrived since the last call. The flag says whether anything
    /// changed, progress included.
    pub fn drain(&mut self) -> (bool, Vec<Event<P>>) {
        let mut changed = false;
        let mut events = Vec::new();
        while let Ok(incoming) = self.incoming.try_recv() {
            changed = true;
            match incoming {
                Incoming::Message(Message::Response { id, outcome }) => {
                    if let Some(id) = id.as_u64()
                        && let Some(pending) = self.pending.remove(&id)
                    {
                        events.push(Event::Answer {
                            id,
                            purpose: pending.purpose,
                            outcome,
                        });
                    }
                }
                Incoming::Message(Message::Notification { method, params })
                    if method == PROGRESS =>
                {
                    if let Ok(progress) = serde_json::from_value::<Progress>(params)
                        && let Some(pending) = progress
                            .id
                            .as_u64()
                            .and_then(|id| self.pending.get_mut(&id))
                    {
                        pending.progress = Some(progress);
                    }
                }
                // The server sends nothing else unasked.
                Incoming::Message(_) => {}
                Incoming::Ended(ended) => {
                    self.closed = true;
                    self.input = None;
                    let why = ended.describe();
                    let mut ids: Vec<u64> = self.pending.keys().copied().collect();
                    ids.sort_unstable();
                    for id in ids {
                        let pending = self.pending.remove(&id).expect("listed");
                        events.push(Event::Answer {
                            id,
                            purpose: pending.purpose,
                            outcome: Err(RpcError::new(RpcError::INTERNAL, why.clone())),
                        });
                    }
                    events.push(Event::Closed(ended));
                }
            }
        }
        (changed, events)
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }
}
