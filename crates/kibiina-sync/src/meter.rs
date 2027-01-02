//! Counting what crosses a blind store. Costs nothing when unused.
//!
//! A person on a metered link pays for every byte, so every road to a store
//! should be able to say how much it moved. [`MeteredStore`] wraps any store and
//! counts calls and payload bytes (names and bodies, no protocol overhead). The
//! link-budget tests and any "data used" line in an app read it.

use std::sync::Mutex;

use crate::blind::{BlindStore, StoreError};

/// Calls and bytes seen by a [`MeteredStore`]. Payload bytes only: names and
/// bodies, not the headers of whatever road carries them.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Meter {
    pub puts: u64,
    /// Puts that wrote a new name.
    pub puts_written: u64,
    pub gets: u64,
    /// Gets that found nothing.
    pub get_misses: u64,
    pub lists: u64,
    /// Names returned by all lists.
    pub names_listed: u64,
    /// Bytes sent to the store: names, prefixes and bodies.
    pub up: u64,
    /// Bytes received: bodies and listed names.
    pub down: u64,
    /// Bytes of bodies sent in puts that found the name taken. Sent for nothing.
    pub put_bytes_refused: u64,
}

impl Meter {
    /// Calls of every kind.
    pub fn calls(&self) -> u64 {
        self.puts + self.gets + self.lists
    }

    /// What was counted since `earlier`.
    pub fn since(&self, earlier: &Meter) -> Meter {
        Meter {
            puts: self.puts - earlier.puts,
            puts_written: self.puts_written - earlier.puts_written,
            gets: self.gets - earlier.gets,
            get_misses: self.get_misses - earlier.get_misses,
            lists: self.lists - earlier.lists,
            names_listed: self.names_listed - earlier.names_listed,
            up: self.up - earlier.up,
            down: self.down - earlier.down,
            put_bytes_refused: self.put_bytes_refused - earlier.put_bytes_refused,
        }
    }
}

/// A store that counts. See the module notes.
pub struct MeteredStore<S> {
    inner: S,
    meter: Mutex<Meter>,
}

impl<S: BlindStore> MeteredStore<S> {
    pub fn new(inner: S) -> Self {
        Self {
            inner,
            meter: Mutex::new(Meter::default()),
        }
    }

    /// The counts so far.
    pub fn meter(&self) -> Meter {
        *self.meter.lock().expect("meter lock")
    }

    pub fn inner(&self) -> &S {
        &self.inner
    }

    fn with(&self, f: impl FnOnce(&mut Meter)) {
        f(&mut self.meter.lock().expect("meter lock"));
    }
}

impl<S: BlindStore> BlindStore for MeteredStore<S> {
    fn there(&self) -> Result<bool, StoreError> {
        self.inner.there()
    }

    fn put_if_absent(&self, name: &str, bytes: &[u8]) -> Result<bool, StoreError> {
        let wrote = self.inner.put_if_absent(name, bytes)?;
        self.with(|m| {
            m.puts += 1;
            m.up += (name.len() + bytes.len()) as u64;
            if wrote {
                m.puts_written += 1;
            } else {
                m.put_bytes_refused += bytes.len() as u64;
            }
        });
        Ok(wrote)
    }

    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError> {
        let got = self.inner.get(name)?;
        self.with(|m| {
            m.gets += 1;
            m.up += name.len() as u64;
            match &got {
                Some(b) => m.down += b.len() as u64,
                None => m.get_misses += 1,
            }
        });
        Ok(got)
    }

    fn list(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
        let names = self.inner.list(prefix)?;
        self.count_list(prefix.len(), &names);
        Ok(names)
    }

    fn list_after(&self, prefix: &str, after: &str) -> Result<Vec<String>, StoreError> {
        let names = self.inner.list_after(prefix, after)?;
        self.count_list(prefix.len() + after.len(), &names);
        Ok(names)
    }

    fn answers_heads(&self) -> bool {
        self.inner.answers_heads()
    }

    fn heads(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
        let names = self.inner.heads(prefix)?;
        self.count_list(prefix.len(), &names);
        Ok(names)
    }

    fn place(&self) -> String {
        self.inner.place()
    }
}

impl<S: BlindStore> MeteredStore<S> {
    fn count_list(&self, up: usize, names: &[String]) {
        {
            self.with(|m| {
                m.lists += 1;
                m.up += up as u64;
                m.names_listed += names.len() as u64;
                m.down += names.iter().map(|n| n.len() as u64 + 1).sum::<u64>();
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blind::MemBlindStore;

    #[test]
    fn counts_calls_and_bytes() {
        let s = MeteredStore::new(MemBlindStore::new());
        assert!(s.put_if_absent("a/b", b"hello").unwrap());
        assert!(!s.put_if_absent("a/b", b"hello").unwrap());
        assert_eq!(s.get("a/b").unwrap().unwrap(), b"hello");
        assert!(s.get("a/c").unwrap().is_none());
        assert_eq!(s.list("a/").unwrap(), vec!["a/b".to_string()]);
        let m = s.meter();
        assert_eq!(
            (m.puts, m.puts_written, m.gets, m.get_misses, m.lists),
            (2, 1, 2, 1, 1)
        );
        assert_eq!(m.put_bytes_refused, 5);
        assert_eq!(m.up, 2 * (3 + 5) + 3 + 3 + 2);
        assert_eq!(m.down, 5 + 4);
        assert_eq!(m.calls(), 5);
        let before = s.meter();
        s.list("a/").unwrap();
        assert_eq!(s.meter().since(&before).lists, 1);
        assert_eq!(s.meter().since(&before).up, 2);
    }

    #[test]
    fn a_failed_call_counts_nothing() {
        let s = MeteredStore::new(MemBlindStore::new());
        assert!(s.put_if_absent("../bad", b"x").is_err());
        assert_eq!(s.meter(), Meter::default());
    }
}
