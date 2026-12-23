//! The core trust gaps of the ADR-0039 change: an admin chain a member cannot
//! walk (G-250), a key of one of two sibling rotations that was never handed
//! over (G-251), a member that says nothing while it waits (G-254), a stamp from
//! far in the future (G-136) and plain situations reported as their own kind of
//! error (G-104).
//!
//! Real SQLite, real files, real crypto. Keys are made fresh in throwaway
//! folders.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use kibiina_core::role::Role;
use kibiina_node::Profile;

static N: AtomicU32 = AtomicU32::new(0);

struct Tmp(PathBuf);
impl Tmp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "kibiina-trust-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
    fn profile(&self, name: &str) -> Profile {
        Profile::open(&self.0.join(name), name).unwrap()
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

fn short(p: &Profile) -> String {
    p.device_id().to_hex()[..12].to_string()
}

fn sync_all(all: &mut [&mut Profile]) {
    for _ in 0..4 {
        for p in all.iter_mut() {
            p.sync().unwrap();
        }
    }
}

/// An owner, a second admin and two writers, all synced through one folder.
struct Farm {
    t: Tmp,
    folder: PathBuf,
    owner: Profile,
    manager: Profile,
    x: Profile,
    y: Profile,
}

impl Farm {
    fn new() -> Self {
        let t = Tmp::new();
        let folder = t.0.join("shared");
        let mut owner = t.profile("owner");
        owner.init("farm").unwrap();
        owner.set_folder(&folder).unwrap();
        owner.sync().unwrap();
        let mut join = |name: &str, role: Role| {
            let mut p = t.profile(name);
            let invite = owner.invite(&p.join_request_code(), role, &[]).unwrap();
            p.join(&invite, Some(&folder)).unwrap();
            owner.sync().unwrap();
            p.sync().unwrap();
            p
        };
        let mut manager = join("manager", Role::Admin);
        let mut x = join("x", Role::Writer);
        let mut y = join("y", Role::Writer);
        sync_all(&mut [&mut owner, &mut manager, &mut x, &mut y]);
        Farm {
            t,
            folder,
            owner,
            manager,
            x,
            y,
        }
    }

    /// The manager admits a new writer. Nothing is synced.
    fn manager_admits(&mut self, name: &str) -> Profile {
        let mut p = self.t.profile(name);
        let invite = self
            .manager
            .invite(&p.join_request_code(), Role::Writer, &[])
            .unwrap();
        p.join(&invite, Some(&self.folder)).unwrap();
        p
    }
}

/// G-250. The manager admits a phone while the owner removes someone. The owner
/// wrote under the new key before hearing of the phone, so the phone cannot walk
/// the owner's chain, and the manager is never seen again.
#[test]
fn a_member_gets_past_an_admin_chain_sealed_under_a_key_it_lacks() {
    let mut f = Farm::new();
    let gone = short(&f.x);
    f.owner.remove(&gone).unwrap();
    f.owner.add("note", "milk, after the removal").unwrap();
    let mut phone = f.manager_admits("phone");
    f.manager.sync().unwrap();
    phone.sync().unwrap();
    // Only the owner and the phone are left.
    sync_all(&mut [&mut f.owner, &mut phone]);
    assert!(
        reads(&phone, "milk, after the removal"),
        "{:?}",
        texts(&phone)
    );
    phone.add("note", "from the phone").unwrap();
    sync_all(&mut [&mut phone, &mut f.owner]);
    assert!(reads(&f.owner, "from the phone"));
}

/// G-251. Two admins each remove someone, so the epoch has two keys. A phone the
/// manager admits holds only the manager's, and is still owed the owner's.
#[test]
fn a_member_is_given_both_keys_of_an_epoch_that_has_two() {
    let mut f = Farm::new();
    let (x, y) = (short(&f.x), short(&f.y));
    f.owner.remove(&x).unwrap();
    f.owner.add("note", "owner, before meeting").unwrap();
    f.manager.remove(&y).unwrap();
    let mut phone = f.manager_admits("phone");
    f.manager.sync().unwrap();
    phone.sync().unwrap();
    sync_all(&mut [&mut f.owner, &mut f.manager, &mut phone]);
    assert!(
        reads(&phone, "owner, before meeting"),
        "{:?}",
        texts(&phone)
    );
}

/// G-254. A phone that is owed a key says so, and says what to do.
#[test]
fn health_says_that_an_admin_needs_to_sync() {
    let mut f = Farm::new();
    let gone = short(&f.x);
    f.owner.remove(&gone).unwrap();
    f.owner.add("note", "milk, after the removal").unwrap();
    f.owner.sync().unwrap();
    // The manager admits the phone and hands it the history as a file, without
    // ever hearing of the removal. No admin who holds the new key has synced
    // since.
    let mut phone = f.manager_admits("phone");
    let bundle = f.manager.export().unwrap();
    phone.import(&bundle).unwrap();
    phone.sync().unwrap();
    let why = phone.status().unwrap().health.reasons.join("; ");
    assert!(why.contains("an admin needs to sync"), "{why}");

    // The owner gets the same file, so hears of the phone, and syncs: the line
    // goes.
    f.owner.import(&bundle).unwrap();
    sync_all(&mut [&mut f.owner, &mut phone]);
    let why = phone.status().unwrap().health.reasons.join("; ");
    assert!(!why.contains("an admin needs to sync"), "{why}");
}

/// G-136, the warning only. Replay order is unchanged.
#[test]
fn health_warns_about_records_dated_far_in_the_future() {
    let mut f = Farm::new();
    f.manager.add("note", "stamped now").unwrap();
    sync_all(&mut [&mut f.manager, &mut f.owner]);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let today = f.owner.status_at(now).unwrap().health.reasons.join("; ");
    assert!(!today.contains("ahead"), "{today}");
    // Seen from three days earlier, every record is more than a day ahead.
    let early = f.owner.status_at(now - 3 * 86_400_000).unwrap();
    let why = early.health.reasons.join("; ");
    assert!(why.contains("manager"), "{why}");
    assert!(why.contains("more than a day ahead"), "{why}");
}

/// G-104. Plain situations have their own names, not "bad encoding".
#[test]
fn plain_situations_are_not_encoding_errors() {
    let t = Tmp::new();
    let mut alone = t.profile("alone");
    let e = alone.add("note", "nowhere to put it").unwrap_err();
    assert_eq!(e.kind(), "NotInCircle");
    alone.init("farm").unwrap();
    assert_eq!(alone.sync().unwrap_err().kind(), "NoFolder");
    assert_eq!(alone.init("again").unwrap_err().kind(), "AlreadyInCircle");
    let e = alone.set_place("zz", "home").unwrap_err();
    assert_eq!(e.kind(), "Refused");
    assert!(!e.to_string().contains("bad encoding"), "{e}");
}
