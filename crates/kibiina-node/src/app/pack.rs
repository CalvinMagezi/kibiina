//! Building and signing a release (ADR-0033). This is the publisher's side:
//! the format and the checks a device makes are in `kibiina-release`.

use std::collections::BTreeSet;

use kibiina_core::crypto::Entropy;
use kibiina_core::error::Error;
use kibiina_release::keys::ReleaseKey;
use kibiina_release::release::{Carried, FileEntry, Manifest};
use kibiina_release::{bad, check_app_name, check_path, file_hash};

use super::page::{START_PATH, WORKER_PATH};
use super::secrets::find_secrets;

/// Everything `pack` needs besides the folder.
pub struct PackInput<'a> {
    pub app: &'a str,
    pub version: u64,
    pub created_ms: u64,
    pub prev: Option<[u8; 32]>,
    pub entry: &'a str,
    /// Paths that look like a secret and were looked at anyway (G-240).
    pub allow_secrets: &'a [String],
}

/// Build a signed, carried release from files already read: `(path, bytes)`.
pub fn pack(
    key: &ReleaseKey,
    input: &PackInput<'_>,
    mut files: Vec<(String, Vec<u8>)>,
    entropy: &dyn Entropy,
) -> Result<Carried, Error> {
    check_app_name(input.app).map_err(bad)?;
    // A phone that follows the change would refuse it, so do not make it.
    if key
        .changes()
        .iter()
        .filter_map(|c| c.last_good(input.app))
        .any(|last_good| input.version <= last_good)
    {
        return Err(bad(
            "the version must be higher than the last good one named at the key change",
        ));
    }
    if !find_secrets(&files, input.allow_secrets).is_empty() {
        return Err(bad(
            "a file looks like a key or a password, and a release is public",
        ));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut seen = BTreeSet::new();
    let mut entries = Vec::with_capacity(files.len());
    for (path, bytes) in &files {
        check_path(path).map_err(bad)?;
        if path == START_PATH || path == WORKER_PATH {
            return Err(bad(
                "kibiina-start.js and kibiina-sw.js are added by app serve",
            ));
        }
        if !seen.insert(path.clone()) {
            return Err(bad("two files have one path"));
        }
        entries.push(FileEntry {
            path: path.clone(),
            size: bytes.len() as u64,
            hash: file_hash(bytes),
        });
    }
    let manifest = Manifest {
        app: input.app.to_string(),
        version: input.version,
        created_ms: input.created_ms,
        prev: input.prev,
        entry: input.entry.to_string(),
        spare: *key.spare(),
        rule: key.rule().cloned(),
        files: entries,
    };
    // Refuse here what a device would refuse later, so a bad release is never signed.
    Manifest::decode(&manifest.encode())?;
    let release = key
        .sign(&manifest, entropy)
        .ok_or(bad("the post-quantum signature could not be made"))?;
    Ok(Carried {
        release,
        changes: key.changes().to_vec(),
        files: files.into_iter().map(|(_, b)| b).collect(),
    })
}
