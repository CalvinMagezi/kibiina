//! kibiina-core: the types, rules and merge logic of a circle.
//!
//! This crate does no I/O, reads no clock and draws no randomness. Everything
//! it needs from the outside world comes in through the traits in [`crypto`].
//! That keeps it small enough to compile to WebAssembly, to run under a
//! deterministic simulator, and to review.
//!
//! Status: M1. Deterministic encoding, sealing, the seven ingest checks, forks,
//! the clock and replay are here. Circle membership arrives in M2 (see
//! `docs/BUILD_PLAN.md`). No cryptographic implementation lives in this crate:
//! `kibiina-crypto` supplies one behind the traits in [`crypto`] (ADR-0006).

pub mod cbor;
pub mod circle;
pub mod codec;
pub mod crypto;
pub mod entry;
pub mod error;
pub mod heads;
pub mod hex;
pub mod hlc;
pub mod ids;
pub mod log;
pub mod membership;
pub mod role;
pub mod seal;
pub mod suite;

pub use entry::{Entry, EntryClass, Header, Hlc};
pub use error::Error;
pub use heads::Heads;
pub use ids::{CircleId, DeviceId, EntryId, Epoch};
pub use role::Role;
