//! kibiina-net: a blind store served over HTTP (the hub), and the client that
//! talks to it. Both are plain `std`: no async runtime, no TLS stack, no
//! third-party HTTP code, so the command stays one small static file that
//! builds on a phone.
//!
//! The hub never sees a key and never reads what it keeps (ADR-0004, ADR-0010).
//! It has two roads (ADR-0023). The **secure road** runs the same HTTP inside a
//! Noise channel ([`wire`]), and talks only to devices on its [`roster`], which
//! follows the circle's membership. The **plain road** carries a shared token
//! and the proof scheme in [`auth`], and shows names, sizes and times to a
//! watcher. Reading across the open internet still wants a tunnel or a VPN
//! (`docs/HUB.md`). The contract and the reasons are in ADR-0021 and ADR-0023.

pub mod auth;
pub mod client;
pub mod http;
pub mod roster;
pub mod secrets;
pub mod server;
pub mod share;
pub mod url;
pub mod wire;

pub use client::{HttpStore, Notice, Retry, SecretSent, Stats};
pub use roster::{Level, Roster, RosterError};
pub use secrets::{Secrets, SecretsError};
pub use server::{Hub, HubConfig, HubHandle, MAX_OBJECT, MIN_EXPECT, SecureConfig};
pub use share::Shares;
pub use url::HubUrl;
pub use wire::Link;
