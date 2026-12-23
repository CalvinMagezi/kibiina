//! G-413: a device that keeps two copies of its circle (a hub and a shared
//! folder, played here by two folders) must send every record to both, however
//! long the history is. Real SQLite, real crypto, throwaway keys.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use kibiina_core::role::Role;
use kibiina_node::Profile;
use kibiina_sync::DirBlindStore;

static N: AtomicU32 = AtomicU32::new(0);

struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "kibiina-test-{}-{}-{name}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
    fn path(&self, sub: &str) -> PathBuf {
        self.0.join(sub)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn texts(p: &Profile) -> Vec<String> {
    p.list().unwrap().into_iter().map(|r| r.text).collect()
}

#[test]
fn a_long_history_still_reaches_both_places() {
    let t = Tmp::new("two-places");
    let hub = DirBlindStore::new(t.path("hub"));
    let folder = DirBlindStore::new(t.path("folder"));
    let mut owner = Profile::open(&t.path("owner"), "owner laptop").unwrap();
    owner.init("farm").unwrap();
    // One sync per record, so there are more files than it takes for the device
    // to stop listing whole directories.
    for i in 0..80 {
        owner.add("farm.note", &format!("record {i}")).unwrap();
        owner.sync_with(&hub).unwrap();
        owner.sync_with(&folder).unwrap();
    }
    owner.add("farm.note", "the last one").unwrap();
    owner.sync_with(&hub).unwrap();
    owner.sync_with(&folder).unwrap();

    // A phone that only ever sees the folder gets everything.
    for (place, name) in [(&folder, "folder"), (&hub, "hub")] {
        let mut phone = Profile::open(&t.path(name).join("phone"), "farm phone").unwrap();
        let invite = owner
            .invite(&phone.join_request_code(), Role::Writer, &[])
            .unwrap();
        phone.join(&invite, None).unwrap();
        owner.sync_with(&hub).unwrap();
        owner.sync_with(&folder).unwrap();
        phone.sync_with(place).unwrap();
        let got = texts(&phone);
        assert!(
            got.contains(&"the last one".to_string()),
            "the {name} is missing the newest record: it has {} of 81",
            got.len()
        );
        assert_eq!(got.len(), 81, "the {name}");
    }
}
