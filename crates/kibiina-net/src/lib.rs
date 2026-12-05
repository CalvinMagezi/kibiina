//! kibiina-net: a blind store served over HTTP (the hub), and the client that
//! talks to it. Both are plain `std`: no async runtime, no TLS stack, no
//! third-party HTTP code, so the command stays one small static file that
//! builds on a phone.
//!
//! The hub never sees a key and never reads what it keeps (ADR-0004, ADR-0010).
//! What crosses the road is ciphertext, so a watcher learns tags, sizes and
//! times, and the proof scheme in [`auth`] keeps the token off the road.
//! Reading across the open internet still wants a tunnel or a VPN
//! (`docs/HUB.md`). The contract and the reasons are in ADR-0020.

pub mod auth;
pub mod client;
pub mod http;
pub mod server;
pub mod url;

pub use client::{HttpStore, Retry, Stats};
pub use server::{Hub, HubConfig, HubHandle, MAX_OBJECT};
pub use url::HubUrl;
