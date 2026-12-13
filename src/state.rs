//! What the audio thread, the streaming thread, the http server and the editor
//! share. No locks on the audio thread: it only writes into the ring.

use std::collections::VecDeque;
use std::net::{Shutdown, TcpStream};

use bytes::Bytes;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// The one port the plugin owns. A second instance cannot have it.
pub const PORT: u16 = 8765;

/// Id for one open connection, so shutdown can find it again.
static NEXT_CONN: AtomicU64 = AtomicU64::new(1);

/// One phone page that is polling for messages.
pub struct PhoneLink {
    pub id: String,
    queue: Mutex<VecDeque<String>>,
    cv: Condvar,
}

impl PhoneLink {
    pub fn new(id: String) -> Arc<Self> {
        Arc::new(Self {
            id,
            queue: Mutex::new(VecDeque::new()),
            cv: Condvar::new(),
        })
    }

    pub fn push(&self, msg: String) {
        {
            let mut q = self.queue.lock().unwrap();
            q.push_back(msg);
            if q.len() > 64 {
                q.pop_front();
            }
        }
        self.cv.notify_all();
    }

    /// Wait at most `wait` for one or more messages, then take all of them.
    pub fn take(&self, wait: Duration) -> Vec<String> {
        let queue = self.queue.lock().unwrap();
        let mut queue = if queue.is_empty() {
            match self.cv.wait_timeout(queue, wait) {
                Ok((guard, _)) => guard,
                Err(poisoned) => poisoned.into_inner().0,
            }
        } else {
            queue
        };
        queue.drain(..).collect()
    }
}

/// How far the handshake got. Each stage keeps its last state, in order, so a
/// failed connection says where it stopped. Read by the headless test only.
#[derive(Default)]
pub struct Report {
    stages: Mutex<Vec<(String, String)>>,
}

impl Report {
    pub fn set(&self, name: &str, text: impl Into<String>) {
        let text = text.into();
        let mut stages = self.stages.lock().unwrap();
        if let Some(entry) = stages.iter_mut().find(|(n, _)| n == name) {
            entry.1 = text;
        } else {
            stages.push((name.to_string(), text));
        }
    }

    pub fn resolve(&self, name: &str) {
        self.set(name, "ok");
    }

    /// The stages as `name: text` lines, in the order they first appeared.
    pub fn lines(&self) -> Vec<String> {
        self.stages
            .lock()
            .unwrap()
            .iter()
            .map(|(name, text)| format!("{name}: {text}"))
            .collect()
    }
}

/// One `/pcm` listener: a bounded ring of chunks. The stream thread pushes and
/// never waits. A page that stops reading loses its oldest audio at once, so no
/// listener is ever handed seconds of old mix: not after a reload, not after a
/// hidden tab, not on a slow socket.
pub struct PcmSink {
    queue: Mutex<VecDeque<(Bytes, u32)>>,
    cv: Condvar,
    frames: AtomicU64,
    closed: AtomicBool,
}

/// How much audio one listener may hold when it reads slower than the stream:
/// 40 ms. The pump sends every 2 ms, so that is at most 20 chunks. Small on
/// purpose: this ring covers the write jitter of a socket, not a phone's jitter
/// buffer, and a bigger one would become the delay it is meant to prevent.
pub const PCM_HOLD_FRAMES: u64 = 48_000 * 40 / 1000;

impl PcmSink {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            queue: Mutex::new(VecDeque::new()),
            cv: Condvar::new(),
            frames: AtomicU64::new(0),
            closed: AtomicBool::new(false),
        })
    }

    /// Add one chunk and return the frames dropped from the oldest end to make
    /// room. It never blocks, so a slow reader cannot hold up the stream thread.
    pub fn push(&self, chunk: Bytes, frames: u32) -> u64 {
        let mut dropped = 0u64;
        if let Ok(mut queue) = self.queue.lock() {
            let mut held = self.frames.load(Ordering::Relaxed);
            while !queue.is_empty() && held + frames as u64 > PCM_HOLD_FRAMES {
                if let Some((_, old)) = queue.pop_front() {
                    held -= old as u64;
                    dropped += old as u64;
                }
            }
            queue.push_back((chunk, frames));
            self.frames.store(held + frames as u64, Ordering::Relaxed);
        }
        self.cv.notify_all();
        dropped
    }

    /// Wait at most `wait` for one chunk.
    pub fn take(&self, wait: Duration) -> Option<Bytes> {
        let queue = self.queue.lock().ok()?;
        let mut queue = if queue.is_empty() && !self.is_closed() {
            match self.cv.wait_timeout(queue, wait) {
                Ok((guard, _)) => guard,
                Err(poisoned) => poisoned.into_inner().0,
            }
        } else {
            queue
        };
        match queue.pop_front() {
            Some((chunk, frames)) => {
                let held = self.frames.load(Ordering::Relaxed);
                self.frames
                    .store(held.saturating_sub(frames as u64), Ordering::Relaxed);
                Some(chunk)
            }
            None => None,
        }
    }

    /// The session is over: a thread that waits for a chunk wakes at once.
    pub fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.cv.notify_all();
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Relaxed)
    }

    /// Frames of audio held for this listener right now.
    pub fn frames(&self) -> u64 {
        self.frames.load(Ordering::Relaxed)
    }
}

/// A message from the http server to the streaming thread.
pub enum Signal {
    Joined(Arc<PhoneLink>),
    Message(serde_json::Value),
    Left,
}

pub struct Shared {
    /// a phone is connected and audio is flowing
    pub listening: AtomicBool,
    /// another instance already has the port
    pub port_busy: AtomicBool,
    /// opus packets handed to webrtc
    pub packets: AtomicU64,
    /// the address to type on the phone
    pub address: Mutex<String>,
    /// the secret in that address. every request that carries audio or the
    /// api has to present it, so a device that never scanned the qr code
    /// cannot listen to the mix.
    pub token: Mutex<String>,
    /// the phone page that polls right now
    pub connected: Mutex<Option<Arc<PhoneLink>>>,
    pub stop: AtomicBool,
    /// the sample rate of the host
    pub sample_rate: AtomicU32,
    /// how far the last handshake got
    pub report: Report,
    /// send the mix as raw pcm (default) or as opus
    pub lossless: AtomicBool,
    /// open `/pcm` listeners, each with its own bounded ring
    pub pcm_clients: Mutex<Vec<(u64, Arc<PcmSink>)>>,
    /// pcm chunks sent to listeners, and chunks dropped because one fell behind
    pub pcm_sent: AtomicU64,
    pub pcm_dropped: AtomicU64,
    /// 48 khz frames captured since the plug-in started. the page compares its
    /// own play position with it, so it can show the real delay on the phone
    /// instead of the size of its own queue.
    pub pcm_pos: AtomicU64,
    /// every connection that is open right now, with its id. a stop shuts the
    /// socket down, so a thread that is blocked in a read or a write leaves at
    /// once instead of waiting for its timeout.
    sockets: Mutex<Vec<(u64, TcpStream)>>,
    /// how many connection threads are still running
    conns: AtomicUsize,
}

impl Shared {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            listening: AtomicBool::new(false),
            port_busy: AtomicBool::new(false),
            packets: AtomicU64::new(0),
            address: Mutex::new(String::new()),
            token: Mutex::new(String::new()),
            connected: Mutex::new(None),
            stop: AtomicBool::new(false),
            sample_rate: AtomicU32::new(48000),
            report: Report::default(),
            lossless: AtomicBool::new(true),
            pcm_clients: Mutex::new(Vec::new()),
            pcm_sent: AtomicU64::new(0),
            pcm_dropped: AtomicU64::new(0),
            pcm_pos: AtomicU64::new(0),
            sockets: Mutex::new(Vec::new()),
            conns: AtomicUsize::new(0),
        })
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Register one open connection. Returns the id `close_conn` needs.
    pub fn open_conn(&self, socket: TcpStream) -> u64 {
        let id = NEXT_CONN.fetch_add(1, Ordering::SeqCst);
        self.conns.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut sockets) = self.sockets.lock() {
            sockets.push((id, socket));
        }
        id
    }

    pub fn close_conn(&self, id: u64) {
        if let Ok(mut sockets) = self.sockets.lock() {
            sockets.retain(|(open, _)| *open != id);
        }
        self.conns.fetch_sub(1, Ordering::SeqCst);
    }

    /// Shut every client socket down in both directions. A thread that sits in
    /// a blocking read or write wakes up at once with an error and returns, so
    /// a stop does not have to wait for a read timeout or a stalled phone.
    pub fn shutdown_conns(&self) {
        if let Ok(sockets) = self.sockets.lock() {
            for (_, socket) in sockets.iter() {
                let _ = socket.shutdown(Shutdown::Both);
            }
        }
    }

    /// Drop the pcm queues, so a writer that waits for the next chunk wakes at
    /// once with `Disconnected` instead of waiting out its timeout.
    pub fn drop_pcm_clients(&self) {
        if let Ok(mut clients) = self.pcm_clients.lock() {
            for (_, sink) in clients.iter() {
                sink.close();
            }
            clients.clear();
        }
    }

    /// Connection threads that are still running.
    pub fn conns(&self) -> usize {
        self.conns.load(Ordering::SeqCst)
    }

    /// How many phones are playing right now. Every open `/pcm` body counts,
    /// and an opus peer counts as one.
    pub fn phones(&self) -> usize {
        let lossless = self.pcm_clients.lock().map(|c| c.len()).unwrap_or(0);
        let opus = if self.listening.load(Ordering::Relaxed) {
            1
        } else {
            0
        };
        lossless + opus
    }
}
