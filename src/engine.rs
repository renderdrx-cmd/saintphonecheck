//! The plugin side of the engine. It owns the ring, the streaming thread and
//! the state the editor reads. The server starts when the editor opens and
//! stops when the plugin is destroyed.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread::JoinHandle;

#[cfg(feature = "plugin")]
use nih_plug::prelude::*;

use crate::ring::{Producer, Ring};
use crate::state::Shared;

pub struct Engine {
    shared: Arc<Shared>,
    inner: Option<Inner>,
}

struct Inner {
    producer: Producer,
    join: Option<JoinHandle<()>>,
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
        if self.inner.is_some() {
            return;
        }
        let (producer, consumer) = Ring::new(1 << 19);
        let join = crate::stream::spawn(self.shared.clone(), consumer);
        self.inner = Some(Inner {
            producer,
            join: Some(join),
        });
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

impl Drop for Engine {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(inner) = self.inner.take() {
            if let Some(join) = inner.join {
                let _ = join.join();
            }
        }
    }
}
