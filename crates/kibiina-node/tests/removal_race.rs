//! G-134: two admins who each remove a different member before they have heard
//! of each other. Both write a new epoch key. Only one rotation counts, but the
//! admin whose rotation lost keeps its own key, the member the other admin
//! removed holds the key that counts, and the admins cannot read each other.
//!
//! This test fails today. It is a repro for the maintainers, not a gate:
//! `cargo test -p kibiina-node --test removal_race -- --ignored`

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use kibiina_core::role::Role;
use kibiina_node::Profile;

static N: AtomicU32 = AtomicU32::new(0);

struct Tmp(PathBuf);
impl Tmp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "kibiina-race-{}-{}",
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

fn texts(p: &Profile) -> Vec<String> {
    p.list().unwrap().into_iter().map(|r| r.text).collect()
}

fn sync_all(all: &mut [&mut Profile]) {
    for _ in 0..3 {
        for p in all.iter_mut() {
            p.sync().unwrap();
        }
    }
}

#[test]
#[ignore = "G-134 is open and this fails today: cargo test -p kibiina-node --test removal_race -- --ignored"]
fn two_admins_removing_different_members_at_once_still_end_with_one_key() {
    let t = Tmp::new();
    let folder = t.0.join("shared");
    let mut owner = Profile::open(&t.0.join("owner"), "owner").unwrap();
    owner.init("farm").unwrap();
    owner.set_folder(&folder).unwrap();
    owner.sync().unwrap();
    let join = |name: &str, role: Role, owner: &mut Profile| {
        let mut p = Profile::open(&t.0.join(name), name).unwrap();
        let invite = owner.invite(&p.join_request_code(), role, &[]).unwrap();
        p.join(&invite, Some(&folder)).unwrap();
        owner.sync().unwrap();
        p.sync().unwrap();
        p
    };
    let mut manager = join("manager", Role::Admin, &mut owner);
    let mut x = join("x", Role::Writer, &mut owner);
    let mut y = join("y", Role::Writer, &mut owner);
    sync_all(&mut [&mut owner, &mut manager, &mut x, &mut y]);

    // Neither admin has heard of the other's removal.
    owner.remove(&x.device_id().to_hex()[..12]).unwrap();
    manager.remove(&y.device_id().to_hex()[..12]).unwrap();
    sync_all(&mut [&mut owner, &mut manager, &mut x, &mut y]);

    owner
        .add("note", "written by the owner after both removals")
        .unwrap();
    manager
        .add("note", "written by the manager after both removals")
        .unwrap();
    sync_all(&mut [&mut owner, &mut manager, &mut x, &mut y]);

    assert_eq!(texts(&owner), texts(&manager), "the admins read each other");
    assert!(
        !texts(&x).iter().any(|s| s.contains("after both")),
        "x was removed"
    );
    assert!(
        !texts(&y).iter().any(|s| s.contains("after both")),
        "y was removed"
    );
}
