//! The readers of app delivery (ADR-0033, ADR-0044). Their bytes come from
//! strangers: a `.kibapp` file off a memory card or a chat, and entries any
//! member can write. A crash here would stop updates on every phone that is
//! handed the file (G-486).

use kibiina_node::app::{Carried, KeyChange, Manifest, SignedRelease, follow};
use kibiina_node::fuzzing as private;

/// The signed list of files.
pub fn manifest(data: &[u8]) {
    if let Ok(m) = Manifest::decode(data) {
        assert_eq!(m.encode(), data, "a release list has one byte string");
    }
}

/// A list with its two signatures, and the check of them.
pub fn release(data: &[u8]) {
    if let Ok(r) = SignedRelease::decode(data) {
        assert_eq!(r.encode(), data, "a signed release has one byte string");
        if let Ok(Some(opened)) = r.open() {
            assert_eq!(opened.manifest.encode(), r.manifest_bytes);
        }
    }
}

/// The carried file: a release, key changes and every file's bytes.
pub fn carried(data: &[u8]) {
    if let Ok(c) = Carried::decode(data) {
        assert_eq!(c.encode(), data, "an app file has one byte string");
        if let Ok(Some(opened)) = c.release.open() {
            let _ = c.check_files(&opened);
        }
    }
}

/// A publisher's change of key, and following it from the key it replaces.
pub fn key_change(data: &[u8]) {
    let looks = KeyChange::looks_like(data);
    if let Ok(c) = KeyChange::decode(data) {
        assert!(looks, "what reads must look like a key change");
        assert_eq!(c.encode(), data, "a key change has one byte string");
        let app = c.apps.first().map_or("", |(a, _)| a.as_str()).to_string();
        let followed = follow(c.from_pin(), &app, &[c.clone(), c.clone()]);
        assert!(followed.steps.len() <= 1, "the same change is one step");
        if followed.steps.len() == 1 {
            assert!(c.verify(), "an unsigned change moved a pin");
        }
    }
}

/// The entry that carries a release in a circle.
pub fn entry(data: &[u8]) {
    if let Ok((r, blobs)) = private::app_entry_decode(data) {
        assert_eq!(
            private::app_entry_encode(&r, &blobs),
            data,
            "an app entry has one byte string"
        );
    }
}

/// An admin's word on who publishes an app.
pub fn pin(data: &[u8]) {
    if let Ok((app, fingerprint)) = private::app_pin_decode(data) {
        assert_eq!(
            private::app_pin_encode(&app, &fingerprint),
            data,
            "a publisher entry has one byte string"
        );
    }
}
