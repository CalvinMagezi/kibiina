//! kibiina-core: the types, rules and merge logic of a circle.
//!
//! This crate does no I/O, reads no clock and draws no randomness. Everything
//! it needs from the outside world comes in through the traits in [`crypto`].
//! That keeps it small enough to compile to WebAssembly, to run under a
//! deterministic simulator, and to review.
//!
//! Status: skeleton. Types and pure helpers are real and tested. Signing,
//! verification and the circle state machine arrive in milestones M1 and M2
//! (see `docs/BUILD_PLAN.md`). No cryptographic implementation ships here
//! until the spike in ADR-0003 has chosen one.

pub mod crypto;
pub mod entry;
pub mod error;
pub mod heads;
pub mod hex;
pub mod ids;
pub mod role;

pub use entry::{Entry, EntryClass, Header, Hlc};
pub use error::Error;
pub use heads::Heads;
pub use ids::{CircleId, DeviceId, EntryId, Epoch};
pub use role::Role;
