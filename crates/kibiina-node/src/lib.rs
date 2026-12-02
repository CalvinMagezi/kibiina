//! kibiina-node: what one device does. Keys on disk, a circle in SQLite,
//! join requests and invites, `.circle` bundles and folder sync. The `kibiina`
//! command is a thin layer over [`Profile`].

pub mod bundle;
pub mod code;
pub mod profile;

pub use profile::{Created, Profile, Row};
