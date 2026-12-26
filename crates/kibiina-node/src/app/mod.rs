//! Hosting an app in a circle (ADR-0033 to ADR-0035): a publisher signs a
//! release, any road carries it, a device checks it against a publisher it
//! trusts, keeps the old version beside the new, and runs the checked files
//! from its own storage. See `docs/APP_DELIVERY.md`.

pub mod choice;
pub mod circle;
#[cfg(all(feature = "fuzzing", feature = "native"))]
pub(crate) use circle::{decode as entry_decode, decode_pin, encode as entry_encode, encode_pin};
pub mod install;
pub mod keyfile;
mod pack;
pub mod page;
mod public;
pub mod sandbox;
mod sealed;
pub mod secrets;
pub mod serve;
pub mod trial;

pub use choice::{Choice, Chosen, KIND_CHOICE};
pub use circle::{
    CirclePin, KIND_KEY_CHANGE, KIND_PIN, KIND_RELEASE, Next, Offer, Offered, Outcome, UpdateReport,
};
pub use install::{Applied, Checked, Installed, Installer, Moved, Refusal, Switched};
pub use kibiina_release::keys::{Followed, Identity, KeyChange, ReleaseKey, SpareKey, follow};
pub use kibiina_release::release::{
    Carried, FileEntry, Manifest, SignedRelease, parse_fingerprint, show_fingerprint,
};
// The format and the rules live in their own crate, shared with the browser
// guard (ADR-0061). The old paths still work.
pub use kibiina_release::rule::{Approval, Rule};
pub use kibiina_release::{check_app_name, file_hash, keys, release, rule};
pub use pack::{PackInput, pack};
pub use sandbox::{Bridge, Sandbox};
pub use secrets::find_secrets;
pub use trial::{Opening, promises_to_confirm};

/// Files read from a folder as `(path, bytes)`, and `(path, why)` for those left out.
pub type FolderFiles = (Vec<(String, Vec<u8>)>, Vec<(String, String)>);

/// Read every file under `root` for a release. Hidden names and links are left
/// out, as `keep` does. A file over the size a blob may have stops the pack.
pub fn read_folder(root: &std::path::Path) -> Result<FolderFiles, kibiina_core::error::Error> {
    let (files, skipped) = crate::keep::walk(root)?;
    let mut out = Vec::with_capacity(files.len());
    for (path, full) in files {
        let bytes = std::fs::read(&full).map_err(crate::profile::io)?;
        if bytes.len() > crate::blob::MAX_BLOB_BYTES {
            return Err(kibiina_core::error::Error::Refused(
                "a file is bigger than 32 MiB",
            ));
        }
        out.push((path, bytes));
    }
    Ok((out, skipped))
}
