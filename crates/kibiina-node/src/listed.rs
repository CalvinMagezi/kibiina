//! A blind store that is a snapshot: the names someone listed, the files
//! someone fetched, and a record of what was written. A browser cannot block
//! on the network, so JavaScript lists and fetches first, hands this over, runs
//! the synchronous sync logic, and then uploads what was written.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use kibiina_sync::{BlindStore, StoreError, validate_name};

#[derive(Default)]
struct Inner {
    names: BTreeSet<String>,
    files: BTreeMap<String, Vec<u8>>,
    written: Vec<(String, Vec<u8>)>,
}

/// See the module notes.
#[derive(Default)]
pub struct ListedStore {
    inner: Mutex<Inner>,
}

impl ListedStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// A name the store lists. Its bytes may or may not have been fetched.
    pub fn list_name(&self, name: &str) {
        self.inner
            .lock()
            .expect("lock")
            .names
            .insert(name.to_string());
    }

    /// A file that was fetched. It is listed too.
    pub fn add_file(&self, name: &str, bytes: Vec<u8>) {
        let mut i = self.inner.lock().expect("lock");
        i.names.insert(name.to_string());
        i.files.insert(name.to_string(), bytes);
    }

    /// Everything written since the last call, to upload with put-if-absent.
    pub fn take_written(&self) -> Vec<(String, Vec<u8>)> {
        std::mem::take(&mut self.inner.lock().expect("lock").written)
    }
}

impl BlindStore for ListedStore {
    fn put_if_absent(&self, name: &str, bytes: &[u8]) -> Result<bool, StoreError> {
        validate_name(name)?;
        let mut i = self.inner.lock().expect("lock");
        if i.names.contains(name) {
            return Ok(false);
        }
        i.names.insert(name.to_string());
        i.files.insert(name.to_string(), bytes.to_vec());
        i.written.push((name.to_string(), bytes.to_vec()));
        Ok(true)
    }

    /// Only files that were fetched or written. A name that was listed but not
    /// fetched is absent for now, and is picked up on a later round.
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError> {
        validate_name(name)?;
        Ok(self.inner.lock().expect("lock").files.get(name).cloned())
    }

    fn list(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
        Ok(self
            .inner
            .lock()
            .expect("lock")
            .names
            .iter()
            .filter(|n| n.starts_with(prefix))
            .cloned()
            .collect())
    }
}
