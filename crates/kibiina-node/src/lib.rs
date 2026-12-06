//! kibiina-node: what one device does. Keys on disk, a circle in SQLite,
//! join requests and invites, `.circle` bundles, folder sync, recovery and
//! health. The `kibiina` command is a thin layer over [`Profile`].

#[cfg(all(feature = "native", feature = "pq-checkpoint"))]
pub mod app;
pub mod blob;
pub mod bundle;
pub mod card;
pub mod checkpoint;
pub mod code;
pub mod health;
#[cfg(feature = "native")]
pub mod keep;
pub mod listed;
pub mod peek;
pub mod profile;
pub mod recover;
pub mod snapshot;

pub use profile::{Created, HubRoster, Profile, Row, set_clock};

/// Private parsers, opened for `crates/kibiina-fuzz` and nothing else.
#[cfg(all(feature = "fuzzing", feature = "native"))]
#[doc(hidden)]
pub mod fuzzing {
    use kibiina_core::cbor::Dec;
    use kibiina_core::crypto::Hasher;
    use kibiina_core::error::Error;
    use kibiina_core::ids::{CircleId, DeviceId, EntryId};

    use crate::blob::BlobRef;

    pub type Heads = Vec<(DeviceId, u64, EntryId)>;

    pub fn get_heads(d: &mut Dec) -> Result<Heads, Error> {
        crate::checkpoint::get_heads(d)
    }

    pub fn heads_root(heads: &Heads) -> [u8; 32] {
        crate::checkpoint::heads_root(heads)
    }

    pub fn statement(circle: &CircleId, ms: u64, count: u64, root: &[u8; 32]) -> [u8; 32] {
        crate::checkpoint::statement(circle, ms, count, root)
    }

    pub fn wrap(hasher: &dyn Hasher, kind: &str, body: Vec<u8>) -> String {
        crate::code::wrap(hasher, kind, body)
    }

    pub fn keep_decode(kind: &str, payload: &[u8]) -> Result<(String, Option<BlobRef>), Error> {
        crate::keep::decode(kind, payload)
    }
}
