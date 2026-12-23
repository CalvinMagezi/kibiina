//! The places a device syncs with, and a wrapper that lets a long sync be
//! stopped and watched.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kibiina_net::client::Stats;
use kibiina_node::Profile;
use kibiina_sync::{BlindStore, DirBlindStore, StoreError};

/// One way to reach the circle's files.
pub struct Road {
    pub store: Box<dyn BlindStore>,
    /// Bytes used, for a keeper.
    pub stats: Option<Arc<Stats>>,
}

/// The stores this device syncs with.
pub fn roads(p: &Profile, _home: &Path) -> Vec<Road> {
    let mut out = Vec::new();
    if let Some(f) = p.folder() {
        out.push(Road {
            store: Box::new(DirBlindStore::new(f.to_path_buf())),
            stats: None,
        });
    }
    out
}

/// Bytes a road has moved so far.
pub fn moved(road: &Road) -> u64 {
    road.stats.as_ref().map_or(0, |s| {
        let s = s.snapshot();
        s.sent + s.received
    })
}

/// A store that stops when asked and says what it is doing. Each call checks
/// the flag, so a sync stops between two requests and keeps what arrived.
pub(crate) struct Watched<'a> {
    pub inner: &'a dyn BlindStore,
    pub stop: &'a AtomicBool,
    pub step: &'a dyn Fn(&'static str),
}

impl Watched<'_> {
    fn go(&self, step: &'static str) -> Result<(), StoreError> {
        if self.stop.load(Ordering::Relaxed) {
            return Err(StoreError::Io("cancelled".into()));
        }
        (self.step)(step);
        Ok(())
    }
}

impl BlindStore for Watched<'_> {
    fn put_if_absent(&self, name: &str, bytes: &[u8]) -> Result<bool, StoreError> {
        self.go("send")?;
        self.inner.put_if_absent(name, bytes)
    }

    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.go("fetch")?;
        self.inner.get(name)
    }

    fn list(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
        self.go("connect")?;
        self.inner.list(prefix)
    }

    fn list_after(&self, prefix: &str, after: &str) -> Result<Vec<String>, StoreError> {
        self.go("connect")?;
        self.inner.list_after(prefix, after)
    }

    fn answers_heads(&self) -> bool {
        self.inner.answers_heads()
    }

    fn heads(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
        self.go("connect")?;
        self.inner.heads(prefix)
    }

    fn place(&self) -> String {
        self.inner.place()
    }
}
