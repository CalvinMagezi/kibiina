//! Checkpoint E: two devices converge through a shared folder, and a bundle
//! sent by hand imports. Real SQLite, real files, real crypto. Keys are made
//! fresh for each test in a throwaway folder.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use kibiina_core::role::Role;
use kibiina_node::Profile;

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
fn two_devices_converge_through_a_shared_folder() {
    let t = Tmp::new("pair");
    let folder = t.path("shared");
    let mut owner = Profile::open(&t.path("owner"), "owner laptop").unwrap();
    let created = owner.init("farm").unwrap();
    assert_eq!(created.words.len(), 8);
    owner.set_folder(&folder).unwrap();
    owner.add("farm.note", "bought feed").unwrap();
    owner.sync().unwrap();

    // The manager's device asks to join, the owner invites it.
    let mut manager = Profile::open(&t.path("manager"), "farm iPad").unwrap();
    let request = manager.join_request_code();
    let invite = owner.invite(&request, Role::Writer, &[]).unwrap();
    manager.join(&invite, Some(&folder)).unwrap();

    // Not in the folder until the owner syncs again, then the manager reads it all.
    owner.sync().unwrap();
    let r = manager.sync().unwrap();
    assert_eq!(r.rejected_total(), 0);
    assert_eq!(texts(&manager), vec!["bought feed"]);
    assert_eq!(manager.members().unwrap().len(), 3); // owner, recovery, iPad

    manager.add("farm.milk_sale", "12 litres").unwrap();
    manager.sync().unwrap();
    owner.sync().unwrap();
    assert_eq!(texts(&owner), vec!["bought feed", "12 litres"]);
    assert_eq!(owner.state_hash().unwrap(), manager.state_hash().unwrap());

    // Closing and reopening loses nothing: the log is rebuilt from the file.
    let before = owner.state_hash().unwrap();
    drop(owner);
    let owner = Profile::open(&t.path("owner"), "owner laptop").unwrap();
    assert_eq!(owner.state_hash().unwrap(), before);
    assert_eq!(texts(&owner).len(), 2);
}

#[test]
fn a_bundle_sent_by_hand_imports_cleanly_and_is_safe_to_import_twice() {
    let t = Tmp::new("bundle");
    let mut owner = Profile::open(&t.path("owner"), "owner laptop").unwrap();
    owner.init("farm").unwrap();
    for i in 0..30 {
        owner.add("farm.note", &format!("note {i}")).unwrap();
    }
    let mut relative = Profile::open(&t.path("relative"), "relative phone").unwrap();
    let invite = owner
        .invite(
            &relative.join_request_code(),
            Role::Contributor,
            &["farm.old_record".to_string()],
        )
        .unwrap();
    relative.join(&invite, None).unwrap();

    // No folder at all: the file travels in a chat.
    let bundle = owner.export().unwrap();
    let r = relative.import(&bundle).unwrap();
    assert_eq!(r.rejected_total(), 0);
    assert_eq!(texts(&relative).len(), 30);
    assert_eq!(owner.state_hash().unwrap(), relative.state_hash().unwrap());
    let again = relative.import(&bundle).unwrap();
    assert_eq!(again.stored, 0);

    // A contributor's record travels back the same way. A kind it was not given
    // is kept as evidence and never counts.
    relative.add("farm.old_record", "1998 calf book").unwrap();
    relative.add("farm.milk_sale", "not allowed").unwrap();
    let back = relative.export().unwrap();
    owner.import(&back).unwrap();
    let owner_texts = texts(&owner);
    assert!(owner_texts.contains(&"1998 calf book".to_string()));
    assert!(!owner_texts.contains(&"not allowed".to_string()));
}

#[test]
fn bad_codes_and_wrong_devices_are_refused_with_plain_words() {
    let t = Tmp::new("bad");
    let mut owner = Profile::open(&t.path("owner"), "owner laptop").unwrap();
    owner.init("farm").unwrap();
    let mut a = Profile::open(&t.path("a"), "device a").unwrap();
    let b = Profile::open(&t.path("b"), "device b").unwrap();
    let invite_for_a = owner
        .invite(&a.join_request_code(), Role::Writer, &[])
        .unwrap();
    // The invite was made for device a, not for b.
    let mut b = b;
    let e = b.join(&invite_for_a, None).unwrap_err();
    assert!(e.to_string().contains("another device"), "{e}");
    // A cut-off code does not add up.
    let e = a
        .join(&invite_for_a[..invite_for_a.len() - 10], None)
        .unwrap_err();
    assert!(
        e.to_string().contains("add up") || e.to_string().contains("wrong character"),
        "{e}"
    );
    // A device that is not an admin cannot invite.
    a.join(&invite_for_a, None).unwrap();
    owner.set_folder(&t.path("shared")).unwrap();
    owner.sync().unwrap();
    a.set_folder(&t.path("shared")).unwrap();
    a.sync().unwrap();
    let e = a
        .invite(&b.join_request_code(), Role::Writer, &[])
        .unwrap_err();
    assert!(!e.to_string().is_empty());
    assert_eq!(a.members().unwrap().len(), 3);
}

#[test]
fn a_first_sync_counts_as_it_goes_and_goes_on_after_being_stopped() {
    let t = Tmp::new("steps");
    let folder = t.path("shared");
    let mut owner = Profile::open(&t.path("owner"), "owner laptop").unwrap();
    owner.init("farm").unwrap();
    owner.set_folder(&folder).unwrap();
    let many = vec!["a litre"; 2_500];
    owner.add_many("farm.note", &many).unwrap();
    let mut second = Profile::open(&t.path("second"), "farm iPad").unwrap();
    let invite = owner
        .invite(&second.join_request_code(), Role::Writer, &[])
        .unwrap();
    owner.sync().unwrap();
    second.join(&invite, Some(&folder)).unwrap();

    // The app is stopped at the first count, as a phone may stop it.
    second.on_progress(|_, _| panic!("stopped"));
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| second.sync()));
    assert!(stopped.is_err());
    drop(second);

    // What was checked by then is kept, and the next sync finishes the job.
    let mut second = Profile::open(&t.path("second"), "farm iPad").unwrap();
    let kept = second.list().unwrap().len();
    assert!((900..2_500).contains(&kept), "kept {kept}");
    let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let into = told.clone();
    second.on_progress(move |done, total| into.lock().unwrap().push((done, total)));
    second.sync().unwrap();
    assert_eq!(second.list().unwrap().len(), 2_500);
    owner.sync().unwrap();
    assert_eq!(second.state_hash().unwrap(), owner.state_hash().unwrap());
    let told = told.lock().unwrap();
    assert!(told.len() >= 2, "{told:?}");
    let (done, total) = *told.last().unwrap();
    assert_eq!(done, total);
    // What was kept before the stop is not fetched a second time.
    assert!(total < 2_500, "{told:?}");
}
