//! M4: getting it back. S24 to S29, removal end to end, health, checkpoints and
//! the heartbeat. Real SQLite, real files, real crypto. All keys are made fresh
//! in throwaway folders.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use kibiina_backup::Level;
use kibiina_core::role::Role;
use kibiina_node::Profile;
use kibiina_node::checkpoint::{Checkpoint, Durable, pq_fingerprint, verify, verify_pinned};
use kibiina_sync::{BlindStore, DirBlindStore};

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
fn restore_test_does_not_fail_the_words_over_another_devices_newest_record() {
    let mut w = world("rtest3");
    // As when it lands between the owner's sync and the test reading the place.
    w.manager.add("farm.note", "just sent").unwrap();
    w.manager.sync().unwrap();
    let store = DirBlindStore::new(w.folder.clone());
    let r = w.owner.restore_test(&w.words, &store).unwrap();
    assert!(r.equal, "{r:?}");
    assert_eq!((r.missing, r.extra), (0, 0));
    assert!(texts(&w.owner).contains(&"just sent".to_string()));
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
    // The places are said in the circle, so send them before the words are tried.
    w.owner.sync().unwrap();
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

/// ADR-0019 point 3: a second signature that a quantum computer cannot forge, and
/// the pin that makes it count.
#[test]
fn a_checkpoint_carries_a_post_quantum_signature_and_a_pin_holds_it_to_one_key() {
    let mut w = world("checkpoint-pq");
    let cp = w.owner.checkpoint().unwrap();
    let code = cp.to_code();
    assert!(code.len() > 10_000 && code.len() < 11_000, "{}", code.len());
    let partner = Checkpoint::from_code(&code).unwrap();
    assert_eq!(partner, cp);
    let proof = w.owner.proof(&partner).unwrap();
    let Durable::Yes(fp) = verify(&partner, &proof).unwrap().durable else {
        panic!("a checkpoint made here is durable");
    };
    assert_eq!(fp, pq_fingerprint(&partner.pq.as_ref().unwrap().public));

    // The right pin passes. Another key's pin, and a pin on a checkpoint that
    // has no second signature, do not.
    assert!(verify_pinned(&partner, &proof, Some(fp)).is_ok());
    assert!(verify_pinned(&partner, &proof, Some([7; 32])).is_err());

    // A forger who can redo Ed25519 still cannot make the second signature:
    // a tampered one, one from another statement, or a swapped key all fail.
    let mut tampered = partner.clone();
    tampered.pq.as_mut().unwrap().signature[10] ^= 1;
    assert!(verify(&tampered, &proof).is_err());
    let other = w.owner.checkpoint().unwrap();
    let mut moved = partner.clone();
    moved.pq = other.pq.clone(); // a signature for another moment
    assert!(verify(&moved, &proof).is_err());
    let mut changed = partner.clone();
    changed.count += 1; // the Ed25519 signature no longer fits
    assert!(verify(&changed, &proof).is_err());

    // Without the second signature it is the old kind: valid, and said to be so.
    let mut plain = partner.clone();
    plain.pq = None;
    assert!(Checkpoint::from_code(&plain.to_code()).is_ok());
    assert_eq!(verify(&plain, &proof).unwrap().durable, Durable::No);
    assert!(verify_pinned(&plain, &proof, Some(fp)).is_err());

    // An unknown scheme is named, not guessed at.
    let mut odd = partner.clone();
    odd.pq.as_mut().unwrap().suite = 9;
    assert!(Checkpoint::from_code(&odd.to_code()).is_err());
}

#[test]
fn only_the_device_that_made_a_checkpoint_can_prove_it() {
    let mut w = world("checkpoint2");
    let cp = w.owner.checkpoint().unwrap();
    assert!(w.manager.proof(&cp).is_err());
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

#[test]
fn g030_two_blank_devices_restoring_at_once_take_turns_and_never_fork_the_recovery_member() {
    let mut w = world("g030");
    let store = DirBlindStore::new(w.folder.clone());
    let mut a = Profile::open(&w.t.path("blank-a"), "new laptop").unwrap();
    let mut b = Profile::open(&w.t.path("blank-b"), "new phone").unwrap();
    let pa = a.restore_plan(&w.words).unwrap();
    let pb = b.restore_plan(&w.words).unwrap();
    for (p, plan) in [(&mut a, &pa), (&mut b, &pb)] {
        p.restore_adopt(plan, &store).unwrap();
        p.restore_read(plan, &store).unwrap();
    }
    // Both ask for a turn before either has taken it: the same seq, the same name.
    let ca = a
        .restore_claim(&pa, &store, now())
        .unwrap()
        .expect("a turn is free");
    let cb = b
        .restore_claim(&pb, &store, now())
        .unwrap()
        .expect("a turn looks free to b too");
    assert_eq!(ca.0, cb.0);
    // The store lets only one win.
    assert!(store.put_if_absent(&ca.0, &ca.1).unwrap(), "a wins");
    assert!(
        !store.put_if_absent(&cb.0, &cb.1).unwrap(),
        "b loses and must not write"
    );
    // From now on b is told to wait, not to write.
    assert!(b.restore_claim(&pb, &store, now()).unwrap().is_none());
    a.restore_finish(&pa).unwrap();
    a.sync_with(&store).unwrap();
    // b reads what a wrote, then takes the next turn.
    b.restore_read(&pb, &store).unwrap();
    let cb2 = b
        .restore_claim(&pb, &store, now())
        .unwrap()
        .expect("the next turn is free");
    assert_ne!(cb2.0, ca.0);
    assert!(store.put_if_absent(&cb2.0, &cb2.1).unwrap());
    b.restore_finish(&pb).unwrap();
    b.sync_with(&store).unwrap();
    // Everyone agrees: no fork, both devices are members, the recovery log has two entries.
    w.owner.sync().unwrap();
    a.sync_with(&store).unwrap();
    for p in [&w.owner, &a, &b] {
        assert_eq!(p.fork_count().unwrap(), 0);
    }
    let members = w.owner.members().unwrap();
    for p in [&a, &b] {
        assert!(
            members
                .iter()
                .any(|(d, _, role)| *d == p.device_id() && role == "admin")
        );
    }
    assert_eq!(w.owner.state_hash().unwrap(), b.state_hash().unwrap());
}

#[test]
fn g030_a_turn_taken_and_abandoned_is_given_up_after_a_while() {
    let w = world("g030b");
    let store = DirBlindStore::new(w.folder.clone());
    let mut a = Profile::open(&w.t.path("blank-a"), "new laptop").unwrap();
    let mut b = Profile::open(&w.t.path("blank-b"), "new phone").unwrap();
    let pa = a.restore_plan(&w.words).unwrap();
    let pb = b.restore_plan(&w.words).unwrap();
    for (p, plan) in [(&mut a, &pa), (&mut b, &pb)] {
        p.restore_adopt(plan, &store).unwrap();
        p.restore_read(plan, &store).unwrap();
    }
    let ca = a.restore_claim(&pa, &store, now()).unwrap().unwrap();
    assert!(store.put_if_absent(&ca.0, &ca.1).unwrap());
    // a's battery dies. b waits while the claim is fresh, and takes over when it is not.
    assert!(b.restore_claim(&pb, &store, now()).unwrap().is_none());
    b.set_claim_stale_ms_for_tests(1000);
    let later = now() + 5000;
    let cb = b
        .restore_claim(&pb, &store, later)
        .unwrap()
        .expect("the old claim is abandoned");
    assert!(cb.0.ends_with("-0001.claim"), "{}", cb.0);
    assert!(store.put_if_absent(&cb.0, &cb.1).unwrap());
    b.restore_finish(&pb).unwrap();
}

#[test]
fn g034_lost_words_are_replaced_while_devices_survive_and_the_old_card_stops_working() {
    let mut w = world("g034");
    let old = w.words.clone();
    let new_words = w.owner.replace_recovery().unwrap();
    assert_eq!(new_words.len(), 8);
    let new = new_words.join(" ");
    assert_ne!(new, old);
    // The new key reaches everyone, and the store learns about the new card.
    w.owner.sync().unwrap();
    w.manager.sync().unwrap();
    w.manager
        .add("farm.note", "written after the replacement")
        .unwrap();
    w.manager.sync().unwrap();
    w.owner.sync().unwrap();
    assert!(texts(&w.owner).contains(&"written after the replacement".to_string()));
    let roles: Vec<String> = w
        .owner
        .members()
        .unwrap()
        .into_iter()
        .map(|(_, _, r)| r)
        .collect();
    assert_eq!(
        roles.iter().filter(|r| *r == "recovery").count(),
        1,
        "one recovery member counts"
    );
    assert_eq!(
        roles.iter().filter(|r| *r == "removed").count(),
        1,
        "the old one is closed"
    );

    // The old card is refused at once, before it takes anything from the store.
    let mut blank = Profile::open(&w.t.path("blank-old"), "new laptop").unwrap();
    let e = blank
        .restore_from_folder(&old, &w.folder)
        .unwrap_err()
        .to_string();
    assert!(e.contains("old recovery words"), "{e}");
    assert!(blank.circle().is_none(), "no partial state");
    // The new card brings everything back, including what was written after.
    let mut blank = Profile::open(&w.t.path("blank-new"), "new laptop").unwrap();
    blank.restore_from_folder(&new, &w.folder).unwrap();
    assert!(texts(&blank).contains(&"written after the replacement".to_string()));
    // The restore test passes with the new words and says no to the old ones.
    let store = DirBlindStore::new(w.folder.clone());
    w.owner.sync().unwrap(); // the restored device added itself: take that in first
    assert!(w.owner.restore_test(&new, &store).unwrap().equal);
    assert!(w.owner.restore_test(&old, &store).is_err());
    // A second replacement works the same way.
    let third = w.owner.replace_recovery().unwrap().join(" ");
    w.owner.sync().unwrap();
    assert!(w.owner.restore_test(&third, &store).unwrap().equal);
    assert!(w.owner.restore_test(&new, &store).is_err());
}

#[test]
fn g034_only_an_admin_can_replace_the_words() {
    let mut w = world("g034b");
    // The manager's iPad is a writer: its attempt is written but never counts.
    let e = w.manager.replace_recovery().unwrap_err().to_string();
    assert!(!e.is_empty());
    let roles: Vec<String> = w
        .manager
        .members()
        .unwrap()
        .into_iter()
        .map(|(_, _, r)| r)
        .collect();
    assert_eq!(roles.iter().filter(|r| *r == "recovery").count(), 1);
    assert!(!roles.iter().any(|r| r == "removed"));
}

/// G-049: a restore that broke after it read the circle can be run again.
#[test]
fn g049_a_restore_that_broke_part_way_can_be_run_again() {
    let w = world("g049a");
    let store = DirBlindStore::new(w.folder.clone());
    let mut a = Profile::open(&w.t.path("blank-a"), "new laptop").unwrap();
    let pa = a.restore_plan(&w.words).unwrap();
    a.restore_adopt(&pa, &store).unwrap();
    // The link breaks here. The command is closed and run again.
    drop(a);
    let mut a = Profile::open(&w.t.path("blank-a"), "new laptop").unwrap();
    a.restore(&w.words, &store).expect("the second try works");
    assert_eq!(texts(&a), vec!["first note", "12 litres"]);
}

/// G-049: a device that lost its turn must not upload what it signed, or the
/// recovery member's log forks and the words stop working.
#[test]
fn g049_a_slow_device_that_was_overtaken_uploads_nothing() {
    let mut w = world("g049b");
    let store = DirBlindStore::new(w.folder.clone());
    let mut a = Profile::open(&w.t.path("blank-a"), "new laptop").unwrap();
    let mut b = Profile::open(&w.t.path("blank-b"), "new phone").unwrap();
    let pa = a.restore_plan(&w.words).unwrap();
    let pb = b.restore_plan(&w.words).unwrap();
    for (p, plan) in [(&mut a, &pa), (&mut b, &pb)] {
        p.restore_adopt(plan, &store).unwrap();
        p.restore_read(plan, &store).unwrap();
    }
    let ca = a.restore_claim(&pa, &store, now()).unwrap().unwrap();
    assert!(store.put_if_absent(&ca.0, &ca.1).unwrap());
    a.restore_finish(&pa).unwrap(); // signed, but the link is too slow to send
    b.set_claim_stale_ms_for_tests(1000);
    let cb = b.restore_claim(&pb, &store, now() + 5000).unwrap().unwrap();
    assert!(store.put_if_absent(&cb.0, &cb.1).unwrap());
    b.restore_finish(&pb).unwrap();
    b.sync_with(&store).unwrap();
    // The link comes back for a.
    let err = a.sync_with(&store).expect_err("a has lost its turn");
    assert!(
        err.to_string().contains("another device took over"),
        "{err}"
    );
    w.owner.sync().unwrap();
    assert_eq!(w.owner.fork_count().unwrap(), 0);
    // The words still work.
    let mut c = Profile::open(&w.t.path("blank-c"), "third").unwrap();
    c.restore(&w.words, &store)
        .expect("the words still open the circle");
}

/// G-049: a person who knows the other device has stopped need not wait the
/// whole 15 minutes, but a turn just taken is still not snatched.
#[test]
fn g049_a_person_can_take_over_a_dead_restore_after_two_minutes() {
    let w = world("g049c");
    let store = DirBlindStore::new(w.folder.clone());
    let mut a = Profile::open(&w.t.path("blank-a"), "new laptop").unwrap();
    let mut b = Profile::open(&w.t.path("blank-b"), "new phone").unwrap();
    let pa = a.restore_plan(&w.words).unwrap();
    let pb = b.restore_plan(&w.words).unwrap();
    for (p, plan) in [(&mut a, &pa), (&mut b, &pb)] {
        p.restore_adopt(plan, &store).unwrap();
        p.restore_read(plan, &store).unwrap();
    }
    let taken = now();
    let ca = a.restore_claim(&pa, &store, taken).unwrap().unwrap();
    assert!(store.put_if_absent(&ca.0, &ca.1).unwrap());
    let minute = 60_000;
    assert!(
        b.restore_claim(&pb, &store, taken + 3 * minute)
            .unwrap()
            .is_none()
    );
    b.take_over_restore_turn();
    assert!(
        b.restore_claim(&pb, &store, taken + minute)
            .unwrap()
            .is_none()
    );
    let cb = b
        .restore_claim(&pb, &store, taken + 3 * minute)
        .unwrap()
        .expect("taken over");
    assert!(cb.0.ends_with("-0001.claim"), "{}", cb.0);
    // A holder whose clock ran an hour ahead can be taken over too.
    assert!(
        b.restore_claim(&pb, &store, taken - 60 * minute)
            .unwrap()
            .is_some()
    );
}

/// G-535, ADR-0065. With no folder and no hub left, a carried file and the words
/// are enough.
#[test]
fn a_blank_device_restores_from_a_carried_file_and_the_words_alone() {
    let mut w = world("carried");
    let file = w.owner.export().unwrap();
    let live_hash = w.owner.state_hash().unwrap();
    let mut blank = Profile::open(&w.t.path("blank"), "new phone").unwrap();
    let (report, newer) = blank
        .restore_from_bundle(&w.words, &file)
        .expect("the words and the file are enough");
    assert_eq!(report.state_hash, live_hash);
    assert_eq!(texts(&blank), vec!["first note", "12 litres"]);
    let rows = blank.status().unwrap().rows;
    assert!(
        rows.iter().any(|r| r.is_me && r.last_seen_ms.is_none()),
        "nothing left this device: {rows:?}"
    );
    blank.add("farm.note", "written after the restore").unwrap();

    // Nothing the old file held is lost from the new one.
    let old = kibiina_node::bundle::decode_bundle(&file).unwrap();
    let new = kibiina_node::bundle::decode_bundle(&newer).unwrap();
    assert!(old.iter().all(|f| new.contains(f)));

    // A second device from the updated file signs after the first, not beside it.
    let mut second = Profile::open(&w.t.path("second"), "another phone").unwrap();
    second.restore_from_bundle(&w.words, &newer).unwrap();
    let back = second.export().unwrap();
    w.owner.import(&back).unwrap();
    w.owner.import(&blank.export().unwrap()).unwrap();
    let members = w.owner.members().unwrap();
    for d in [blank.device_id(), second.device_id()] {
        assert!(members.iter().any(|(id, _, _)| *id == d), "{members:?}");
    }
    assert_eq!(w.owner.fork_count().unwrap(), 0);

    // And the restored device can use a folder later, as any member does.
    blank.set_folder(&w.folder).unwrap();
    blank.sync().unwrap();
    w.manager.sync().unwrap();
    assert!(texts(&w.manager).contains(&"written after the restore".to_string()));
}

#[test]
fn a_carried_file_refuses_wrong_words_replaced_words_and_files_without_a_way_in() {
    let mut w = world("carried-no");
    let file = w.owner.export().unwrap();
    let other = world("carried-other");
    let mut blank = Profile::open(&w.t.path("blank"), "new phone").unwrap();
    let e = blank.restore_from_bundle(&other.words, &file).unwrap_err();
    assert!(e.to_string().contains("do not open this file"), "{e}");

    // A file from before ADR-0065 holds segments and no pointer.
    let segments: Vec<_> = kibiina_node::bundle::decode_bundle(&file)
        .unwrap()
        .into_iter()
        .filter(|(n, _)| !n.ends_with(".ptr"))
        .collect();
    let old = kibiina_node::bundle::encode_bundle(&segments);
    let e = blank.restore_from_bundle(&w.words, &old).unwrap_err();
    assert!(e.to_string().contains("older version"), "{e}");

    // Words that were replaced say so from a newer file.
    let fresh_words = w.owner.replace_recovery().unwrap().join(" ");
    let newer = w.owner.export().unwrap();
    let e = blank.restore_from_bundle(&w.words, &newer).unwrap_err();
    assert!(matches!(e, kibiina_core::Error::OldWords), "{e}");
    // The device is still blank after all those refusals.
    blank.restore_from_bundle(&fresh_words, &newer).unwrap();
}

#[test]
fn others_hear_once_of_a_device_that_joins_or_leaves() {
    let mut w = world("comings");
    w.owner.sync().unwrap();
    w.manager.sync().unwrap();
    assert_eq!(w.owner.comings().unwrap(), Default::default());
    assert_eq!(w.manager.comings().unwrap(), Default::default());

    let mut third = Profile::open(&w.t.path("third"), "home laptop").unwrap();
    let invite = w
        .owner
        .invite(&third.join_request_code(), Role::Writer, &[])
        .unwrap();
    // A device that has joined but received nothing yet must not later report
    // the whole circle as new.
    third.join(&invite, Some(&w.folder)).unwrap();
    assert_eq!(third.comings().unwrap(), Default::default());
    w.owner.sync().unwrap();
    third.sync().unwrap();
    w.manager.sync().unwrap();
    assert_eq!(third.comings().unwrap(), Default::default());
    // The admin who let it in needs no telling.
    assert_eq!(w.owner.comings().unwrap(), Default::default());
    let news = w.manager.comings().unwrap();
    assert_eq!(
        news.joined,
        vec![(third.device_id(), "home laptop".to_string())]
    );
    assert!(news.left.is_empty());
    assert_eq!(w.manager.comings().unwrap(), Default::default());

    w.owner.remove(&third.device_id().to_hex()[..8]).unwrap();
    w.owner.sync().unwrap();
    w.manager.sync().unwrap();
    assert_eq!(w.owner.comings().unwrap(), Default::default());
    let news = w.manager.comings().unwrap();
    assert!(news.joined.is_empty());
    assert_eq!(news.left.len(), 1);
    assert_eq!(news.left[0].0, third.device_id());
}
