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
//! watcher. A hub may sit on the open internet with the secure road alone,
//! where the channel is also post-quantum ([`pq`], ADR-0056). The contract and
//! the reasons are in `docs/HUB.md`, ADR-0021 and ADR-0023.
//!
//! A router gives the hub a new address now and then. A device then asks the
//! networks it is on ([`find`]) and remembers where the hub answered ([`book`]),
//! so nobody types an address again (ADR-0052).

pub mod auth;
pub mod book;
pub mod client;
pub mod find;
pub mod http;
pub mod lan;
pub mod pair;
pub mod pq;
pub mod roster;
pub mod secrets;
pub mod server;
pub mod share;
pub mod url;
pub mod wire;

pub use book::AddressBook;
pub use client::{HttpStore, Notice, Retry, SecretSent, Stats};
pub use find::{Responder, Search};
pub use pq::{HubKem, PqCache};
pub use roster::{Level, Roster, RosterError};
pub use secrets::{Secrets, SecretsError};
pub use server::{Discover, Hub, HubConfig, HubHandle, MAX_OBJECT, MIN_EXPECT, SecureConfig};
pub use share::Shares;
pub use url::HubUrl;
pub use wire::Link;
