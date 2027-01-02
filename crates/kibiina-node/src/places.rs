//! What a device notes about each place it syncs with, and the one check it
//! makes before writing to a shared folder.

use kibiina_core::error::Error;
use kibiina_sync::BlindStore;

use crate::profile::Profile;

/// When a sync with a place last finished.
pub(crate) const SYNCED: &str = "synced";
/// What the last check of a place found (`evidence.rs`).
pub(crate) const CHECKED: &str = "checked";
/// What is noted about each place a device syncs with, as `<what>/<place>`.
pub(crate) const PLACE_NOTES: [&str; 5] = [
    "last_full_listing",
    "pushed_through",
    "pointer_published",
    SYNCED,
    CHECKED,
];

impl Profile {
    /// A shared folder this device has sent to that is now missing or empty is
    /// a drive that is not plugged in, or a mount point with nothing on it.
    /// Writing there would leave the only "copy" on this disk and call it sent
    /// (G-860). A hub's own folder is not the shared folder and is not asked.
    pub(crate) fn refuse_a_lost_folder(&self, store: &dyn BlindStore) -> Result<(), Error> {
        let place = store.place();
        let shared = self.folder();
        if shared.is_some_and(|f| place == format!("dir:{}", f.display()))
            && self.pushed_through(&place)? > 0
            && !store.there().map_err(|e| Error::Storage(e.to_string()))?
        {
            return Err(Error::Refused(
                "the shared folder is not there right now, or it is empty: is its drive plugged in? Nothing was sent. To use another folder from now on, run `kibiina sync --folder <another folder>`",
            ));
        }
        Ok(())
    }
}
