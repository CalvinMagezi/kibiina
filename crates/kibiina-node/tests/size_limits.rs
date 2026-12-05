//! G-132: a record the format cannot carry is refused when it is written, not
//! stored and then refused by every reader, this device's own file included.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use kibiina_core::codec::MAX_PAYLOAD;
use kibiina_node::Profile;

static N: AtomicU32 = AtomicU32::new(0);

struct Tmp(PathBuf);
impl Tmp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "kibiina-size-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_record_over_the_limit_is_refused_and_the_profile_still_opens() {
    let t = Tmp::new();
    let dir = t.0.join("a");
    {
        let mut a = Profile::open(&dir, "laptop").unwrap();
        a.init("notes").unwrap();
        a.add("note", "small").unwrap();
        let err = a.add("note", &"x".repeat(MAX_PAYLOAD + 1)).unwrap_err();
        assert!(err.to_string().contains("too big"), "{err}");
        // The biggest record that fits is kept.
        a.add("note", &"y".repeat(MAX_PAYLOAD)).unwrap();
    }
    let a = Profile::open(&dir, "laptop").expect("the file opens again");
    assert_eq!(a.list().unwrap().len(), 2);
}
