//! G-134, ADR-0030: admins who each remove a different member before they have
//! heard of each other. Both write a new epoch key. Both removals must hold, the
//! admins must read each other, and a removed member must not read what is
//! written once the admins have met.
//!
//! Real SQLite, real files, real crypto. Keys are made fresh in throwaway
//! folders.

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

fn reads(p: &Profile, what: &str) -> bool {
    texts(p).iter().any(|s| s == what)
}

fn sync_all(all: &mut [&mut Profile]) {
    for _ in 0..4 {
        for p in all.iter_mut() {
            p.sync().unwrap();
        }
    }
}

/// A circle with an owner and the devices joined to it, all synced.
struct Farm {
    t: Tmp,
    folder: PathBuf,
    words: String,
    owner: Profile,
}

impl Farm {
    fn new() -> Self {
        let t = Tmp::new();
        let folder = t.0.join("shared");
        let mut owner = Profile::open(&t.0.join("owner"), "owner").unwrap();
        let created = owner.init("farm").unwrap();
        owner.set_folder(&folder).unwrap();
        owner.sync().unwrap();
        Farm {
            t,
            folder,
            words: created.words.join(" "),
            owner,
        }
    }

    fn join(&mut self, name: &str, role: Role) -> Profile {
        let mut p = Profile::open(&self.t.0.join(name), name).unwrap();
        let invite = self
            .owner
            .invite(&p.join_request_code(), role, &[])
            .unwrap();
        p.join(&invite, Some(&self.folder)).unwrap();
        self.owner.sync().unwrap();
        p.sync().unwrap();
        p
    }
}

fn short(p: &Profile) -> String {
    p.device_id().to_hex()[..12].to_string()
}

#[test]
fn two_admins_removing_different_members_at_once_still_end_with_one_key() {
    let mut farm = Farm::new();
    let mut manager = farm.join("manager", Role::Admin);
    let mut x = farm.join("x", Role::Writer);
    let mut y = farm.join("y", Role::Writer);
    let mut owner = std::mem::replace(
        &mut farm.owner,
        Profile::open(&farm.t.0.join("unused"), "unused").unwrap(),
    );
    sync_all(&mut [&mut owner, &mut manager, &mut x, &mut y]);

    // Neither admin has heard of the other's removal.
    owner.remove(&short(&x)).unwrap();
    manager.remove(&short(&y)).unwrap();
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

#[test]
fn the_admin_whose_key_lost_keeps_writing_and_the_other_admin_reads_it() {
    let mut farm = Farm::new();
    let mut manager = farm.join("manager", Role::Admin);
    let mut x = farm.join("x", Role::Writer);
    let mut y = farm.join("y", Role::Writer);
    let mut owner = std::mem::replace(
        &mut farm.owner,
        Profile::open(&farm.t.0.join("unused"), "unused").unwrap(),
    );
    sync_all(&mut [&mut owner, &mut manager, &mut x, &mut y]);

    owner.remove(&short(&x)).unwrap();
    manager.remove(&short(&y)).unwrap();
    // Each writes under the key it made, before the two have met.
    owner.add("note", "owner, before meeting").unwrap();
    manager.add("note", "manager, before meeting").unwrap();
    sync_all(&mut [&mut owner, &mut manager, &mut x, &mut y]);

    for p in [&owner, &manager] {
        assert!(reads(p, "owner, before meeting"), "{:?}", texts(p));
        assert!(reads(p, "manager, before meeting"), "{:?}", texts(p));
    }
    // After they met, whatever either writes is closed to both removed devices.
    owner.add("note", "owner, after meeting").unwrap();
    manager.add("note", "manager, after meeting").unwrap();
    sync_all(&mut [&mut owner, &mut manager, &mut x, &mut y]);
    assert!(reads(&owner, "manager, after meeting"));
    assert!(reads(&manager, "owner, after meeting"));
    for gone in [&x, &y] {
        assert!(!reads(gone, "owner, after meeting"), "{:?}", texts(gone));
        assert!(!reads(gone, "manager, after meeting"), "{:?}", texts(gone));
    }
    // What was written before the admins met was sealed under a key that a removed
    // device may hold, and removal stops the future, not the past (spec 02): the
    // test does not say whether x or y can read it.
}

#[test]
fn a_device_that_joins_after_the_race_reads_what_both_admins_wrote() {
    let mut farm = Farm::new();
    let mut manager = farm.join("manager", Role::Admin);
    let mut x = farm.join("x", Role::Writer);
    let mut y = farm.join("y", Role::Writer);
    let mut owner = std::mem::replace(
        &mut farm.owner,
        Profile::open(&farm.t.0.join("unused"), "unused").unwrap(),
    );
    sync_all(&mut [&mut owner, &mut manager, &mut x, &mut y]);
    owner.remove(&short(&x)).unwrap();
    manager.remove(&short(&y)).unwrap();
    owner.add("note", "owner, before meeting").unwrap();
    manager.add("note", "manager, before meeting").unwrap();
    sync_all(&mut [&mut owner, &mut manager, &mut x, &mut y]);

    // A new writer is invited by the owner. The invite carries every key.
    let mut z = Profile::open(&farm.t.0.join("z"), "z").unwrap();
    let invite = owner
        .invite(&z.join_request_code(), Role::Writer, &[])
        .unwrap();
    z.join(&invite, Some(&farm.folder)).unwrap();
    sync_all(&mut [&mut owner, &mut manager, &mut z]);
    assert!(reads(&z, "owner, before meeting"), "{:?}", texts(&z));
    assert!(reads(&z, "manager, before meeting"), "{:?}", texts(&z));
    z.add("note", "z, after joining").unwrap();
    sync_all(&mut [&mut owner, &mut manager, &mut z, &mut x, &mut y]);
    assert!(reads(&owner, "z, after joining") && reads(&manager, "z, after joining"));
    assert!(!reads(&x, "z, after joining") && !reads(&y, "z, after joining"));
}

#[test]
fn every_key_is_kept_across_a_restart_and_the_circle_still_reads_and_writes() {
    let mut farm = Farm::new();
    let mut manager = farm.join("manager", Role::Admin);
    let mut x = farm.join("x", Role::Writer);
    let mut y = farm.join("y", Role::Writer);
    let mut owner = std::mem::replace(
        &mut farm.owner,
        Profile::open(&farm.t.0.join("unused"), "unused").unwrap(),
    );
    sync_all(&mut [&mut owner, &mut manager, &mut x, &mut y]);
    owner.remove(&short(&x)).unwrap();
    manager.remove(&short(&y)).unwrap();
    sync_all(&mut [&mut owner, &mut manager, &mut x, &mut y]);
    let keys = owner.key_count();
    assert!(
        keys >= 4,
        "epoch 0, two for epoch 1, one more after: {keys}"
    );
    let before = texts(&owner);
    drop(owner);

    let mut owner = Profile::open(&farm.t.0.join("owner"), "owner").unwrap();
    assert_eq!(owner.key_count(), keys, "no key was lost");
    assert_eq!(texts(&owner), before);
    owner.add("note", "after the restart").unwrap();
    sync_all(&mut [&mut owner, &mut manager]);
    assert!(reads(&manager, "after the restart"));
    assert!(!reads(&x, "after the restart") && !reads(&y, "after the restart"));
}

#[test]
fn the_words_still_bring_everything_back_after_the_race() {
    let mut farm = Farm::new();
    let mut manager = farm.join("manager", Role::Admin);
    let mut x = farm.join("x", Role::Writer);
    let mut y = farm.join("y", Role::Writer);
    let mut owner = std::mem::replace(
        &mut farm.owner,
        Profile::open(&farm.t.0.join("unused"), "unused").unwrap(),
    );
    sync_all(&mut [&mut owner, &mut manager, &mut x, &mut y]);
    owner.remove(&short(&x)).unwrap();
    manager.remove(&short(&y)).unwrap();
    owner.add("note", "owner, before meeting").unwrap();
    manager.add("note", "manager, before meeting").unwrap();
    sync_all(&mut [&mut owner, &mut manager, &mut x, &mut y]);
    owner.add("note", "owner, after meeting").unwrap();
    sync_all(&mut [&mut owner, &mut manager]);

    let mut blank = Profile::open(&farm.t.0.join("blank"), "new laptop").unwrap();
    blank
        .restore_from_folder(&farm.words, &farm.folder)
        .expect("the words and the folder are enough");
    for what in [
        "owner, before meeting",
        "manager, before meeting",
        "owner, after meeting",
    ] {
        assert!(reads(&blank, what), "{what}: {:?}", texts(&blank));
    }
}

/// A tiny deterministic shuffle. TEST ONLY.
fn order(seed: u64, n: usize) -> Vec<usize> {
    let mut v: Vec<usize> = (0..n).collect();
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    for i in (1..n).rev() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        v.swap(i, (x % (i as u64 + 1)) as usize);
    }
    v
}

#[test]
fn three_admins_each_removing_a_different_writer_end_with_one_circle_whatever_the_order() {
    for seed in 0..6u64 {
        let mut farm = Farm::new();
        let mut a2 = farm.join("a2", Role::Admin);
        let mut a3 = farm.join("a3", Role::Admin);
        let mut w1 = farm.join("w1", Role::Writer);
        let mut w2 = farm.join("w2", Role::Writer);
        let mut w3 = farm.join("w3", Role::Writer);
        let mut keeper = farm.join("keeper", Role::Writer);
        let mut owner = std::mem::replace(
            &mut farm.owner,
            Profile::open(&farm.t.0.join("unused"), "unused").unwrap(),
        );
        sync_all(&mut [
            &mut owner,
            &mut a2,
            &mut a3,
            &mut w1,
            &mut w2,
            &mut w3,
            &mut keeper,
        ]);

        // All three act alone.
        owner.remove(&short(&w1)).unwrap();
        a2.remove(&short(&w2)).unwrap();
        a3.remove(&short(&w3)).unwrap();

        // Then the devices meet in a different order each time, a few rounds.
        for _ in 0..4 {
            let mut all: Vec<&mut Profile> = vec![
                &mut owner,
                &mut a2,
                &mut a3,
                &mut w1,
                &mut w2,
                &mut w3,
                &mut keeper,
            ];
            let idx = order(seed, all.len());
            for i in idx {
                all[i].sync().unwrap();
            }
        }
        owner.add("note", "after all three").unwrap();
        a2.add("note", "after all three, too").unwrap();
        keeper.add("note", "from the keeper").unwrap();
        sync_all(&mut [
            &mut owner,
            &mut a2,
            &mut a3,
            &mut w1,
            &mut w2,
            &mut w3,
            &mut keeper,
        ]);

        let expect = texts(&owner);
        for p in [&a2, &a3, &keeper] {
            assert_eq!(texts(p), expect, "seed {seed}: the circle differs");
        }
        assert!(expect.iter().any(|s| s == "after all three"));
        assert!(expect.iter().any(|s| s == "from the keeper"));
        for gone in [&w1, &w2, &w3] {
            let t = texts(gone);
            assert!(
                !t.iter()
                    .any(|s| s.starts_with("after all") || s.starts_with("from the")),
                "seed {seed}: a removed device reads new records: {t:?}"
            );
        }
    }
}

#[test]
fn a_device_admitted_while_another_admin_removes_someone_is_given_the_new_key_too() {
    // G-179, ADR-0031. The manager removes x and writes a record under the new
    // key. Before the owner hears of it, the owner admits z with the one key it
    // holds. z must read the record from the gap, and a carry gives it the key
    // without a new rotation for everyone.
    let mut farm = Farm::new();
    let mut manager = farm.join("manager", Role::Admin);
    let mut x = farm.join("x", Role::Writer);
    let mut owner = std::mem::replace(
        &mut farm.owner,
        Profile::open(&farm.t.0.join("unused"), "unused").unwrap(),
    );
    sync_all(&mut [&mut owner, &mut manager, &mut x]);

    manager.remove(&short(&x)).unwrap();
    manager.add("note", "written in the gap").unwrap();
    let mut z = Profile::open(&farm.t.0.join("z"), "z").unwrap();
    let invite = owner
        .invite(&z.join_request_code(), Role::Writer, &[])
        .unwrap();
    z.join(&invite, Some(&farm.folder)).unwrap();
    sync_all(&mut [&mut owner, &mut manager, &mut z, &mut x]);

    assert_eq!(
        owner.circle().unwrap().state().epoch.0,
        1,
        "a carry is enough: no second rotation"
    );
    assert!(reads(&z, "written in the gap"), "{:?}", texts(&z));
    assert!(!reads(&x, "written in the gap"), "x was removed");
    owner.add("note", "after they met").unwrap();
    sync_all(&mut [&mut owner, &mut manager, &mut z, &mut x]);
    assert!(reads(&z, "after they met"), "{:?}", texts(&z));
    assert!(reads(&manager, "after they met"));
    assert!(!reads(&x, "after they met"));

    // z writes, and the admins read it.
    z.add("note", "from z").unwrap();
    sync_all(&mut [&mut owner, &mut manager, &mut z, &mut x]);
    assert!(reads(&owner, "from z") && reads(&manager, "from z"));
    assert!(!reads(&x, "from z"));

    // The carried keys survive a restart.
    let dir = farm.t.0.join("z");
    drop(z);
    let z = Profile::open(&dir, "z").unwrap();
    assert!(reads(&z, "written in the gap"), "{:?}", texts(&z));
}

#[test]
fn only_an_admin_that_holds_the_missing_key_carries_it_and_only_once() {
    // z is admitted by the owner while the manager removes x. The owner has not
    // heard of the removal and holds no epoch 1 key, so it cannot carry it. The
    // manager does.
    let mut farm = Farm::new();
    let mut manager = farm.join("manager", Role::Admin);
    let mut x = farm.join("x", Role::Writer);
    let mut owner = std::mem::replace(
        &mut farm.owner,
        Profile::open(&farm.t.0.join("unused"), "unused").unwrap(),
    );
    sync_all(&mut [&mut owner, &mut manager, &mut x]);
    manager.remove(&short(&x)).unwrap();
    let mut z = Profile::open(&farm.t.0.join("z"), "z").unwrap();
    let invite = owner
        .invite(&z.join_request_code(), Role::Writer, &[])
        .unwrap();
    z.join(&invite, Some(&farm.folder)).unwrap();
    // The owner syncs before it has seen anything of the manager: nothing to
    // carry, and it must not error.
    let report = owner.sync().unwrap();
    assert_eq!(report.carried, 0);
    let report = manager.sync().unwrap();
    assert_eq!(report.carried, 1, "the manager holds the key z lacks");
    let again = manager.sync().unwrap();
    assert_eq!(again.carried, 0, "once is enough");
}

#[test]
fn an_admin_whose_chain_the_member_cannot_read_leaves_the_carry_to_one_it_can() {
    // The manager wrote under the new key before z joined, so a carry from the
    // manager would sit behind an entry z cannot fetch. It writes none, and the
    // owner, whose chain z reads, writes it. Without this z would never get the
    // key: the state would say it holds it.
    let mut farm = Farm::new();
    let mut manager = farm.join("manager", Role::Admin);
    let mut x = farm.join("x", Role::Writer);
    let mut owner = std::mem::replace(
        &mut farm.owner,
        Profile::open(&farm.t.0.join("unused"), "unused").unwrap(),
    );
    sync_all(&mut [&mut owner, &mut manager, &mut x]);
    manager.remove(&short(&x)).unwrap();
    manager.add("note", "under the new key").unwrap();
    let mut z = Profile::open(&farm.t.0.join("z"), "z").unwrap();
    let invite = owner
        .invite(&z.join_request_code(), Role::Writer, &[])
        .unwrap();
    z.join(&invite, Some(&farm.folder)).unwrap();
    // The owner hears of the removal first and carries; the manager, which hears
    // of z after, writes none.
    let before = manager.sync().unwrap();
    assert_eq!(before.carried, 0, "the manager does not know z yet");
    let report = owner.sync().unwrap();
    assert_eq!(report.carried, 1, "the owner's chain is open to z");
    let report = manager.sync().unwrap();
    assert_eq!(report.carried, 0, "the manager's chain is closed to z");
    sync_all(&mut [&mut owner, &mut manager, &mut z]);
    assert!(reads(&z, "under the new key"), "{:?}", texts(&z));
}
