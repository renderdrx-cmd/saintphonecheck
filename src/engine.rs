//! The plugin side of the engine. It owns the ring, the streaming thread and
//! the state the editor reads. The server starts when the editor opens and
//! stops when the plugin is destroyed.
//!
//! The stop has to be bounded. A host can unload the plug-in (a mixer slot is
//! removed) while the dll is still mapped, so no thread of ours may outlive
//! `Engine::drop` and no thread may be waited for without a deadline.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[cfg(feature = "plugin")]
use nih_plug::prelude::*;

use crate::ring::{Producer, Ring};
use crate::state::{Shared, PORT};
use crate::stream::{self, Threads};

/// How long a stop may take before a late thread is reported and left behind.
/// Shutdown normally finishes in a few milliseconds; this is only the ceiling.
const STOP_WAIT: Duration = Duration::from_millis(250);

pub struct Engine {
    shared: Arc<Shared>,
    inner: Option<Inner>,
}

struct Inner {
    producer: Producer,
    threads: Threads,
}

impl Engine {
    pub fn new() -> Self {
        Self {
            shared: Shared::new(),
            inner: None,
        }
    }

    /// The plug-in's lossless switch. The page reads it from `/api/info`.
    pub fn set_lossless(&self, value: bool) {
        self.shared.lossless.store(value, Ordering::Relaxed);
    }

    pub fn set_sample_rate(&mut self, rate: f32) {
        if rate > 0.0 {
            self.shared
                .sample_rate
                .store(rate.round() as u32, Ordering::Relaxed);
        }
    }

    /// Bind the port and start the streaming thread. Called when the editor
    /// opens; the second call does nothing.
    pub fn start(&mut self) {
        self.start_on(PORT);
    }

    fn start_on(&mut self, port: u16) {
        if self.inner.is_some() {
            return;
        }
        let (producer, consumer) = Ring::new(1 << 19);
        let threads = stream::spawn_on(self.shared.clone(), consumer, port);
        self.inner = Some(Inner { producer, threads });
    }

    /// Bind any free port. The shutdown check uses it, so the rounds of the
    /// check cannot collide with each other or with a running instance.
    #[cfg(test)]
    fn start_for_test(&mut self) {
        self.start_on(0);
    }

    pub fn is_started(&self) -> bool {
        self.inner.is_some()
    }

    /// Audio thread. Copies the input into the ring, never blocks.
    pub fn push(&mut self, left: &[f32], right: &[f32]) {
        if let Some(inner) = self.inner.as_ref() {
            inner.producer.push(left, right);
        }
    }

    pub fn shared(&self) -> Arc<Shared> {
        self.shared.clone()
    }

    #[cfg(feature = "plugin")]
    pub fn editor(&mut self) -> Option<Box<dyn Editor>> {
        self.start();
        crate::ui::create(self.shared.clone())
    }
}

fn finished(handle: &Option<JoinHandle<()>>) -> bool {
    match handle {
        Some(handle) => handle.is_finished(),
        None => true,
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        // a client that is blocked in a read or a write leaves at once
        self.shared.shutdown_conns();
        // and a /pcm writer that waits for the next chunk wakes now
        self.shared.drop_pcm_clients();

        let Some(inner) = self.inner.take() else {
            return;
        };

        // one deadline for everything: the host must not wait longer than this
        let deadline = Instant::now() + STOP_WAIT;
        while Instant::now() < deadline {
            if finished(&inner.threads.stream)
                && finished(&inner.threads.http)
                && self.shared.conns() == 0
            {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }

        if !finished(&inner.threads.stream) {
            eprintln!(
                "saintphonecheck: the stream thread did not stop within {STOP_WAIT:?}, left behind"
            );
        }
        if !finished(&inner.threads.http) {
            eprintln!(
                "saintphonecheck: the http thread did not stop within {STOP_WAIT:?}, left behind"
            );
        }
        let left = self.shared.conns();
        if left > 0 {
            eprintln!(
                "saintphonecheck: {left} connection threads did not stop within {STOP_WAIT:?}, left behind"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpStream;

    fn sleep(ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }

    /// "http://<ip>:<port>/?s=<token>" -> (port, token)
    fn endpoint(shared: &Shared) -> Option<(u16, String)> {
        let address = shared.address.lock().ok()?.clone();
        let rest = address.strip_prefix("http://")?;
        let (host_port, query) = rest.split_once("/?")?;
        let port = host_port.rsplit(':').next()?.parse().ok()?;
        let token = query.strip_prefix("s=")?;
        Some((port, token.to_string()))
    }

    /// Stop the engine with a phone in the middle of the stream and a client
    /// that stopped halfway through its request line. Both threads must leave
    /// inside the deadline, every round.
    #[test]
    fn shutdown_finishes_well_under_the_deadline() {
        let mut worst = Duration::ZERO;
        for round in 0..5 {
            let mut engine = Engine::new();
            engine.start_for_test();

            let shared = engine.shared();
            let mut found = None;
            for _ in 0..200 {
                found = endpoint(&shared);
                if found.is_some() {
                    break;
                }
                sleep(5);
            }
            let (port, token) = found.expect("the server did not come up");

            // audio in the ring, so the /pcm writer has something to send
            let left = vec![0.05f32; 256];
            let right = vec![-0.05f32; 256];
            for _ in 0..8 {
                engine.push(&left, &right);
            }

            // a phone that reads the stream
            let mut phone = TcpStream::connect(("127.0.0.1", port)).expect("phone connect");
            phone
                .set_read_timeout(Some(Duration::from_secs(2)))
                .expect("read timeout");
            write!(
                phone,
                "GET /pcm?s={token} HTTP/1.1\r\nhost: phone\r\n\r\n"
            )
            .expect("phone request");
            let mut head = [0u8; 160];
            let got = phone.read(&mut head).expect("pcm header");
            let head = String::from_utf8_lossy(&head[..got]).to_string();
            assert!(head.contains("200 OK"), "no stream head: {head:?}");

            // and a client that sent half a request line and then went quiet
            let mut idle = TcpStream::connect(("127.0.0.1", port)).expect("idle connect");
            idle.write_all(b"GET /api/inf").expect("idle bytes");

            sleep(30);

            let clock = Instant::now();
            drop(engine);
            let took = clock.elapsed();
            let conns = shared.conns();
            println!("round {round}: engine stop in {took:?}, {conns} connection threads left");
            assert!(
                took < STOP_WAIT,
                "round {round}: the stop took {took:?}, the deadline is {STOP_WAIT:?}"
            );
            assert_eq!(conns, 0, "round {round}: a connection thread outlived the stop");
            worst = worst.max(took);

            drop(phone);
            drop(idle);
        }
        println!("worst stop over 5 rounds: {worst:?}");
        assert!(
            worst < Duration::from_millis(250),
            "worst stop {worst:?} is not well under the deadline"
        );
    }
}
