//! saintphonecheck — the mix of the DAW, live on a phone in the same wifi.
//!
//! Everything here is the shared engine: the ring buffer, the http server that
//! serves the phone page, and the WebRTC peer. The VST3 wrapper and its editor
//! live in `plugin` and are only compiled with the `plugin` feature, so the
//! headless stream test can run the exact same audio path without a DAW.

pub mod engine;
pub mod http;
pub mod ring;
pub mod state;
pub mod stream;

#[cfg(feature = "plugin")]
pub mod plugin;
#[cfg(feature = "plugin")]
pub mod ui;

#[cfg(feature = "plugin")]
pub use plugin::PhoneCheck;
