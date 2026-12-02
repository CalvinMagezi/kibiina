//! M4: getting it back. S24 to S29, removal end to end, health, checkpoints and
//! the heartbeat. Real SQLite, real files, real crypto. All keys are made fresh
//! in throwaway folders.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use kibiina_backup::Level;
use kibiina_core::role::Role;
use kibiina_node::Profile;
use kibiina_node::checkpoint::{Checkpoint, verify};
use kibiina_sync::DirBlindStore;

static N: AtomicU32 = AtomicU32::new(0);
const DAY: u64 = 86_400_000;

struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "kibiina-rec-{}-{}-{name}",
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

/// An owner and a manager in a circle that has been synced both ways.
struct World {
    t: Tmp,
    folder: PathBuf,
    words: String,
    owner: Profile,
    manager: Profile,
}

fn world(name: &str) -> World {
    let t = Tmp::new(name);
    let folder = t.path("shared");
    let mut owner = Profile::open(&t.path("owner"), "owner laptop").unwrap();
    let created = owner.init("farm").unwrap();
    owner.set_folder(&folder).unwrap();
    owner.add("farm.note", "first note").unwrap();
    owner.sync().unwrap();
    let mut manager = Profile::open(&t.path("manager"), "farm iPad").unwrap();
    let invite = owner
        .invite(&manager.join_request_code(), Role::Writer, &[])
        .unwrap();
    manager.join(&invite, Some(&folder)).unwrap();
    owner.sync().unwrap();
    manager.sync().unwrap();
    manager.add("farm.milk_sale", "12 litres").unwrap();
    manager.sync().unwrap();
    owner.sync().unwrap();
    World {
        t,
        folder,
        words: created.words.join(" "),
        owner,
        manager,
    }
}

#[test]
fn s24_a_blank_device_with_only_the_words_and_the_folder_gets_everything_back() {
    let mut w = world("s24");
    let live_hash = w.owner.state_hash().unwrap();
    let mut blank = Profile::open(&w.t.path("blank"), "new laptop").unwrap();
    let report = blank
        .restore_from_folder(&w.words, &w.folder)
        .expect("the words and the folder are enough");
    assert_eq!(
        report.state_hash, live_hash,
        "same history before it added itself"
    );
    assert_eq!(texts(&blank), vec!["first note", "12 litres"]);
    // It is a new member with a new device key, signed in by the recovery member.
    assert_ne!(blank.device_id(), w.owner.device_id());
    let members = blank.members().unwrap();
    assert!(
        members
            .iter()
            .any(|(d, _, role)| *d == blank.device_id() && role == "admin")
    );
    // Everyone else accepts it, and the restored device can write on.
    blank.add("farm.note", "written after the restore").unwrap();
    blank.sync().unwrap();
    w.owner.sync().unwrap();
    assert!(texts(&w.owner).contains(&"written after the restore".to_string()));
    assert_eq!(w.owner.state_hash().unwrap(), blank.state_hash().unwrap());
}

#[test]
fn restore_test_proves_the_promise_without_writing_to_the_store_and_is_recorded() {
    let mut w = world("rtest");
    w.owner.sync().unwrap();
    let names_before = count_files(&w.folder);
    assert!(w.owner.status().unwrap().last_restore_ms.is_none());
    let store = DirBlindStore::new(w.folder.clone());
    let r = w.owner.restore_test(&w.words, &store).unwrap();
    assert!(r.equal, "{r:?}");
    assert_eq!((r.missing, r.extra), (0, 0));
    assert_eq!(
        count_files(&w.folder),
        names_before,
        "the test wrote nothing to the store"
    );
    assert!(w.owner.status().unwrap().last_restore_ms.is_some());
}

fn count_files(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| {
            if e.path().is_dir() {
                count_files(&e.path())
            } else {
                1
            }
        })
        .sum()
}

#[test]
fn restore_test_reports_an_unsynced_live_device_as_different() {
    let mut w = world("rtest2");
    w.owner.add("farm.note", "not sent yet").unwrap(); // written, not synced
    let store = DirBlindStore::new(w.folder.clone());
    let r = w.owner.restore_test(&w.words, &store).unwrap();
    assert!(!r.equal);
    assert_eq!(r.missing, 1);
    assert!(
        w.owner.status().unwrap().last_restore_ms.is_none(),
        "a failed test is not recorded as passed"
    );
}

#[test]
fn s25_a_wrong_word_fails_cleanly_and_leaves_nothing_behind() {
    let w = world("s25");
    let mut words: Vec<&str> = w.words.split(' ').collect();
    // Swap one real word for another real word: a typo that spells a word.
    words[4] = if words[4] == "zoo" { "abandon" } else { "zoo" };
    let wrong = words.join(" ");
    let mut blank = Profile::open(&w.t.path("blank"), "new laptop").unwrap();
    let e = blank
        .restore_from_folder(&wrong, &w.folder)
        .unwrap_err()
        .to_string();
    assert!(e.contains("open nothing"), "{e}");
    assert!(
        !e.contains(&w.words),
        "the message does not repeat or hint at the real words"
    );
    assert!(blank.circle().is_none(), "no partial state");
    // The right folder with the wrong order, and the wrong folder, say the same thing.
    let order = {
        let mut v: Vec<&str> = w.words.split(' ').collect();
        v.swap(0, 1);
        v.join(" ")
    };
    assert_eq!(
        blank
            .restore_from_folder(&order, &w.folder)
            .unwrap_err()
            .to_string(),
        e
    );
    assert_eq!(
        blank
            .restore_from_folder(&w.words, &w.t.path("elsewhere"))
            .unwrap_err()
            .to_string(),
        e
    );
    // A word that is not in the list is named by its position, not its content.
    let misspelt = w
        .words
        .replacen(w.words.split(' ').next().unwrap(), "qqqq", 1);
    let e2 = blank
        .restore_from_folder(&misspelt, &w.folder)
        .unwrap_err()
        .to_string();
    assert!(e2.contains("word 1"), "{e2}");
    assert!(
        blank
            .restore_from_folder("one two three", &w.folder)
            .is_err()
    );
    assert!(blank.circle().is_none());
    // And the right words still work afterwards.
    blank.restore_from_folder(&w.words, &w.folder).unwrap();
}

#[test]
fn s26_a_store_that_lost_its_newest_segments_restores_to_the_older_head_and_peers_fill_the_rest() {
    let mut w = world("s26");
    // A later day of writing, then the store loses it.
    for i in 0..5 {
        w.owner.add("farm.note", &format!("later {i}")).unwrap();
    }
    w.owner.sync().unwrap();
    let live_newest = w.owner.list().unwrap().len();
    // Remove the newest segment files from the folder, but not the pointer.
    let mut segs: Vec<PathBuf> = walk(&w.folder)
        .into_iter()
        .filter(|p| p.extension().is_some_and(|e| e == "seg"))
        .collect();
    segs.sort();
    let lost = segs
        .iter()
        .filter(|p| {
            let n = p.file_name().unwrap().to_string_lossy().into_owned();
            n.starts_with("0000000000000004")
                || n.starts_with("0000000000000005")
                || n.starts_with("0000000000000006")
                || n.starts_with("0000000000000007")
        })
        .cloned()
        .collect::<Vec<_>>();
    assert!(!lost.is_empty());
    for p in &lost {
        std::fs::remove_file(p).unwrap();
    }
    let mut blank = Profile::open(&w.t.path("blank"), "new laptop").unwrap();
    let report = blank.restore_from_folder(&w.words, &w.folder).unwrap();
    assert!(
        blank.list().unwrap().len() < live_newest,
        "restored to an older head"
    );
    assert!(
        report.newest_ms.is_some(),
        "and it says how recent the newest record is"
    );
    // A peer fills the rest: a file carried by hand from the owner.
    let bundle = w.owner.export().unwrap();
    blank.import(&bundle).unwrap();
    assert_eq!(texts(&blank), texts(&w.owner));
}

fn walk(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        if e.path().is_dir() {
            out.extend(walk(&e.path()));
        } else {
            out.push(e.path());
        }
    }
    out
}

#[test]
fn s27_a_copied_device_key_is_caught_as_a_fork_and_nothing_is_merged() {
    let mut w = world("s27");
    // Someone copies the manager's whole profile folder to another machine.
    w.manager.flush().unwrap();
    copy_dir(&w.t.path("manager"), &w.t.path("clone"));
    let mut clone = Profile::open(&w.t.path("clone"), "farm iPad").unwrap();
    assert_eq!(clone.device_id(), w.manager.device_id());
    // Both write, then both sync.
    w.manager.add("farm.milk_sale", "real sale").unwrap();
    clone.add("farm.milk_sale", "copied device's sale").unwrap();
    w.manager.sync().unwrap();
    w.owner.sync().unwrap();
    clone.set_folder(&w.folder).unwrap();
    clone.sync().unwrap();
    w.owner.sync().unwrap();
    assert!(
        w.owner.fork_count().unwrap() + clone.fork_count().unwrap() >= 1,
        "a fork was noticed"
    );
    // The copied device's entry is not silently merged into the history.
    let owner_texts = texts(&w.owner);
    assert!(
        owner_texts.contains(&"real sale".to_string())
            != owner_texts.contains(&"copied device's sale".to_string())
    );
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let name = e.file_name();
        if e.path().is_dir() {
            copy_dir(&e.path(), &to.join(name));
        } else if !name.to_string_lossy().ends_with("-wal")
            && !name.to_string_lossy().ends_with("-shm")
        {
            std::fs::copy(e.path(), to.join(name)).unwrap();
        }
    }
}

#[test]
fn s28_when_only_one_device_survives_the_circle_goes_on_and_health_says_red() {
    let mut w = world("s28");
    let report = w.owner.status().unwrap();
    assert_ne!(report.health.level, Level::Green);
    // The manager's iPad is lost. Remove it. The new key goes to everyone left.
    let lost = w.manager.device_id();
    w.owner.remove(&lost.to_hex()[..10]).unwrap();
    w.owner.add("farm.note", "after the loss").unwrap();
    w.owner.sync().unwrap();
    let rows = w.owner.members().unwrap();
    assert!(
        rows.iter()
            .any(|(d, _, role)| *d == lost && role == "removed")
    );
    // Far in the future nobody else has synced: red, and it says why.
    let later = w
        .owner
        .status_at(w.owner.status().unwrap().now_ms + 40 * DAY)
        .unwrap();
    assert_eq!(later.health.level, Level::Red);
    assert!(!later.health.reasons.is_empty());
    // The lost device cannot read what came after the removal.
    w.manager.sync().unwrap();
    assert!(!texts(&w.manager).contains(&"after the loss".to_string()));
}

#[test]
fn removal_end_to_end_the_third_device_follows_the_new_key_and_the_removed_one_is_locked_out() {
    let mut w = world("remove");
    let mut third = Profile::open(&w.t.path("third"), "home laptop").unwrap();
    let invite = w
        .owner
        .invite(&third.join_request_code(), Role::Writer, &[])
        .unwrap();
    third.join(&invite, Some(&w.folder)).unwrap();
    w.owner.sync().unwrap();
    third.sync().unwrap();
    // The manager's iPad is declared lost. Its last known entry is pinned.
    let lost = w.manager.device_id();
    w.owner.remove(&lost.to_hex()[..10]).unwrap();
    w.owner.add("farm.note", "secret after removal").unwrap();
    w.owner.sync().unwrap();
    // The third device learns the new key from the log itself and reads on.
    third.sync().unwrap();
    assert!(texts(&third).contains(&"secret after removal".to_string()));
    // The iPad writes on with its old key. That never counts, on any device.
    w.manager
        .add("farm.milk_sale", "written after removal")
        .unwrap();
    w.manager.sync().unwrap();
    w.owner.sync().unwrap();
    third.sync().unwrap();
    for p in [&w.owner, &third] {
        assert!(!texts(p).contains(&"written after removal".to_string()));
        assert!(
            texts(p).contains(&"12 litres".to_string()),
            "what it wrote before the pin stays"
        );
    }
    assert_eq!(w.owner.state_hash().unwrap(), third.state_hash().unwrap());
    // The restore pointer follows the key change: the words still open everything.
    let mut blank = Profile::open(&w.t.path("blank"), "new phone").unwrap();
    blank.restore_from_folder(&w.words, &w.folder).unwrap();
    assert!(texts(&blank).contains(&"secret after removal".to_string()));
}

#[test]
fn s29_health_turns_amber_after_35_days_and_red_after_90_without_a_restore_test() {
    let mut w = world("s29");
    let store = DirBlindStore::new(w.folder.clone());
    // Give the circle three fresh copies in two places so only the test age matters.
    let mut third = Profile::open(&w.t.path("third"), "home laptop").unwrap();
    let invite = w
        .owner
        .invite(&third.join_request_code(), Role::Writer, &[])
        .unwrap();
    third.join(&invite, Some(&w.folder)).unwrap();
    w.owner.sync().unwrap();
    third.add("farm.note", "hello").unwrap();
    third.sync().unwrap();
    w.manager.sync().unwrap();
    w.manager.add("farm.note", "still here").unwrap();
    w.manager.sync().unwrap();
    w.owner.sync().unwrap();
    w.owner.set_place("me", "farm").unwrap();
    w.owner
        .set_place(&w.manager.device_id().to_hex()[..8], "farm")
        .unwrap();
    w.owner
        .set_place(&third.device_id().to_hex()[..8], "home")
        .unwrap();
    assert!(w.owner.restore_test(&w.words, &store).unwrap().equal);
    let now = w.owner.status().unwrap().now_ms;
    assert_eq!(w.owner.status_at(now).unwrap().health.level, Level::Green);
    // 36 days on, every copy is also stale, so look only at the restore-test reason.
    let amber = w.owner.status_at(now + 36 * DAY).unwrap();
    assert!(
        amber
            .health
            .reasons
            .iter()
            .any(|r| r.contains("restore test")),
        "{amber:?}"
    );
    let red = w.owner.status_at(now + 91 * DAY).unwrap();
    assert_eq!(red.health.level, Level::Red);
}

#[test]
fn heartbeat_is_written_once_a_day_and_does_not_show_in_the_list() {
    let mut w = world("beat");
    let count = |p: &Profile| {
        p.circle()
            .unwrap()
            .log()
            .chain(&p.device_id())
            .iter()
            .filter(|e| e.header.kind == "kibiina.heartbeat")
            .count()
    };
    // The first sync of a quiet device writes one. A second sync right after does not.
    w.owner.sync().unwrap();
    let a = count(&w.owner);
    w.owner.sync().unwrap();
    assert_eq!(count(&w.owner), a);
    assert!(
        w.owner
            .list()
            .unwrap()
            .iter()
            .all(|r| !r.kind.starts_with("kibiina."))
    );
}

#[test]
fn checkpoint_and_proof_show_history_is_unchanged_without_showing_any_of_it() {
    let mut w = world("checkpoint");
    let cp = w.owner.checkpoint().unwrap();
    let code = cp.to_code();
    assert!(code.starts_with("kib1-chk-"));
    let partner = Checkpoint::from_code(&code).unwrap();
    assert!(partner.signature_ok());
    for i in 0..4 {
        w.owner
            .add("farm.note", &format!("after the checkpoint {i}"))
            .unwrap();
    }
    w.manager.sync().unwrap();
    w.owner.sync().unwrap();
    let proof = w.owner.proof(&partner).unwrap();
    let ok = verify(&partner, &proof).unwrap();
    assert!(ok.entries_since >= 4 && ok.authors_checked >= 2);
    assert!(
        !proof.windows(10).any(|win| win == b"first note"),
        "the proof carries no record text"
    );

    // A changed count, a cut proof or a proof for another checkpoint all fail.
    let mut bad = partner.clone();
    bad.count += 1;
    assert!(verify(&bad, &proof).is_err());
    assert!(verify(&partner, &proof[..proof.len() - 20]).is_err());
    let mut flipped = proof.clone();
    let at = flipped.len() / 2;
    flipped[at] ^= 1;
    assert!(verify(&partner, &flipped).is_err());
    let other = w.owner.checkpoint().unwrap();
    assert!(verify(&other, &proof).is_err());
}

#[test]
fn only_the_device_that_made_a_checkpoint_can_prove_it() {
    let mut w = world("checkpoint2");
    let cp = w.owner.checkpoint().unwrap();
    assert!(w.manager.proof(&cp).is_err());
}
