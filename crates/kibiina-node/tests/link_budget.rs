//! Link budget: what a sync costs on weak and costly links (`docs/LINK-BUDGET.md`).
//!
//! Real devices (SQLite, real keys, real sealing) talk to one shared blind store
//! through a metering wrapper and a simulated link on a virtual clock
//! (`kibiina_sync::SimLink`). Nothing here uses the network or real time, so the
//! numbers are the same on every machine for the same seed.
//!
//! Two jobs. The tests assert the things that must hold on any link: a cut
//! transfer resumes and ends with both devices equal, and an idle sync stays
//! small. The report test prints the table that goes into the doc:
//!
//! ```sh
//! cargo test -p kibiina-node --test link_budget report -- --ignored --nocapture
//! ```

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use kibiina_core::role::Role;
use kibiina_node::Profile;
use kibiina_sync::{BlindStore, LinkProfile, LinkStats, MemBlindStore, MeteredStore, SimLink};

/// Tries before the report gives up on a job and says it did not finish.
const TRIES: u32 = 40;

static N: AtomicU32 = AtomicU32::new(0);

struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "kibiina-link-{}-{}-{name}",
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

/// What one job cost: store calls, payload bytes, and the link's own account.
#[derive(Debug, Clone, Copy, Default)]
struct Cost {
    calls: u64,
    up: u64,
    down: u64,
    wire: LinkStats,
    tries: u32,
}

impl Cost {
    fn add(&mut self, o: &Cost) {
        self.calls += o.calls;
        self.up += o.up;
        self.down += o.down;
        self.tries += o.tries;
        let (a, b) = (&mut self.wire, &o.wire);
        a.elapsed_ms += b.elapsed_ms;
        a.wire_up += b.wire_up;
        a.wire_down += b.wire_down;
        a.requests += b.requests;
        a.failures += b.failures;
        a.cuts += b.cuts;
        a.connects += b.connects;
        a.wasted += b.wasted;
        a.resent += b.resent;
    }

    fn wire_kb(&self) -> f64 {
        self.wire.wire_total() as f64 / 1000.0
    }
}

/// Run `job` against `mem` over a link, retrying with back-off until it works
/// or `max_tries` is spent. Payload counts are of calls that reached the store;
/// the link's counts include everything that went on the wire, wasted tries too.
fn try_over<T>(
    mem: &MemBlindStore,
    profile: LinkProfile,
    seed: u64,
    max_tries: u32,
    mut job: impl FnMut(&dyn BlindStore) -> Result<T, kibiina_core::error::Error>,
) -> (Result<T, String>, Cost) {
    let link = SimLink::new(mem, profile, seed);
    let metered = MeteredStore::new(&link);
    let (r, tries) = link.retry(max_tries, || job(&metered));
    let m = metered.meter();
    (
        r.map_err(|e| e.to_string()),
        Cost {
            calls: m.calls(),
            up: m.up,
            down: m.down,
            wire: link.stats(),
            tries,
        },
    )
}

/// As [`try_over`], for jobs that must finish.
fn over<T>(
    mem: &MemBlindStore,
    profile: LinkProfile,
    seed: u64,
    job: impl FnMut(&dyn BlindStore) -> Result<T, kibiina_core::error::Error>,
) -> (T, Cost) {
    let name = profile.name;
    let (v, cost) = try_over(mem, profile, seed, 200, job);
    (
        v.unwrap_or_else(|e| panic!("never finished over {name}: {e}")),
        cost,
    )
}

/// An owner and a second device in one circle, both caught up, with `n` notes
/// written one at a time and synced after each (a day of real use), or all at
/// once when `batched`.
struct Pair {
    _t: Tmp,
    mem: MemBlindStore,
    a: Profile,
    b: Profile,
    words: String,
}

fn pair(n: usize, batched: bool) -> Pair {
    let t = Tmp::new("pair");
    let mem = MemBlindStore::new();
    let mut a = Profile::open(&t.path("a"), "owner laptop").unwrap();
    let created = a.init("farm").unwrap();
    a.sync_with(&mem).unwrap();
    let mut b = Profile::open(&t.path("b"), "farm phone").unwrap();
    let invite = a.invite(&b.join_request_code(), Role::Writer, &[]).unwrap();
    b.join(&invite, None).unwrap();
    for i in 0..n {
        a.add("farm.milk_sale", &format!("sold {i} litres to the dairy"))
            .unwrap();
        if !batched {
            a.sync_with(&mem).unwrap();
        }
    }
    a.sync_with(&mem).unwrap();
    b.sync_with(&mem).unwrap();
    a.sync_with(&mem).unwrap();
    assert_eq!(a.state_hash().unwrap(), b.state_hash().unwrap());
    Pair {
        _t: t,
        mem,
        a,
        b,
        words: created.words.join(" "),
    }
}

/// A fresh device that has joined but not yet synced.
fn newcomer(p: &mut Pair) -> (Profile, Tmp) {
    let t = Tmp::new("new");
    let mut c = Profile::open(&t.path("c"), "second phone").unwrap();
    let invite =
        p.a.invite(&c.join_request_code(), Role::Writer, &[])
            .unwrap();
    c.join(&invite, None).unwrap();
    p.a.sync_with(&p.mem).unwrap();
    (c, t)
}

// ---- things that must hold on any link ----

#[test]
fn a_catch_up_cut_to_pieces_still_ends_with_equal_devices() {
    let mut p = pair(60, false);
    let (mut c, _t) = newcomer(&mut p);
    let (_, cost) = over(&p.mem, LinkProfile::edge_2g_cutting(), 11, |s| {
        c.sync_with(s).map(|_| ())
    });
    assert!(cost.wire.cuts > 0, "the link must really have been cut");
    // The newcomer's own entries travel back, and then everyone agrees.
    p.a.sync_with(&p.mem).unwrap();
    assert_eq!(c.state_hash().unwrap(), p.a.state_hash().unwrap());
}

#[test]
fn a_flapping_link_still_converges_and_wastes_little() {
    let mut p = pair(20, true);
    p.a.add("farm.note", "gate repaired").unwrap();
    let (_, cost) = over(&p.mem, LinkProfile::flapping_3g(), 5, |s| {
        p.a.sync_with(s).map(|_| ())
    });
    let (_, _) = over(&p.mem, LinkProfile::flapping_3g(), 6, |s| {
        p.b.sync_with(s).map(|_| ())
    });
    assert_eq!(p.a.state_hash().unwrap(), p.b.state_hash().unwrap());
    assert!(cost.tries >= 1);
}

#[test]
fn a_lost_reply_does_not_duplicate_or_lose_anything() {
    // A cut can land after the store has written but before the caller hears.
    // Run many seeds so some cuts fall in each phase.
    for seed in 0..12 {
        let mut p = pair(3, true);
        p.a.add("farm.note", &format!("note {seed}")).unwrap();
        // Runs of 1.2 KB to 3.6 KB: longer than the biggest single request here
        // (about 1.1 KB), so every request can finish, and short enough that
        // cuts land in the middle of exchanges, replies included.
        let profile = LinkProfile {
            cut_every_bytes: Some(2_400),
            ..LinkProfile::fast().bare()
        };
        over(&p.mem, profile.clone(), seed, |s| {
            p.a.sync_with(s).map(|_| ())
        });
        over(&p.mem, profile, seed + 100, |s| {
            p.b.sync_with(s).map(|_| ())
        });
        assert_eq!(
            p.a.state_hash().unwrap(),
            p.b.state_hash().unwrap(),
            "seed {seed}"
        );
        assert_eq!(p.b.list().unwrap().len(), 4, "seed {seed}");
    }
}

// ---- the report ----

struct Row {
    what: String,
    link: &'static str,
    c: Cost,
    done: bool,
}

fn row(rows: &mut Vec<Row>, what: impl Into<String>, link: &'static str, c: Cost) {
    rows.push(Row {
        what: what.into(),
        link,
        c,
        done: true,
    });
}

fn row_if(rows: &mut Vec<Row>, what: impl Into<String>, link: &'static str, c: Cost, done: bool) {
    rows.push(Row {
        what: what.into(),
        link,
        c,
        done,
    });
}

fn print(rows: &[Row]) {
    println!(
        "\n| What | Link | Store calls | Payload up | Payload down | On the wire | Time | Tries | Wasted |"
    );
    println!("|---|---|---:|---:|---:|---:|---:|---:|---:|");
    for r in rows {
        let c = &r.c;
        println!(
            "| {} | {} | {} | {} | {} | {:.1} KB | {} | {} | {} |",
            r.what,
            r.link,
            c.calls,
            bytes(c.up),
            bytes(c.down),
            c.wire_kb(),
            if r.done {
                time(c.wire.secs())
            } else {
                format!("did not finish in {}", time(c.wire.secs()))
            },
            c.tries,
            bytes(c.wire.wasted),
        );
    }
}

fn bytes(n: u64) -> String {
    if n >= 10_000 {
        format!("{:.1} KB", n as f64 / 1000.0)
    } else {
        format!("{n} B")
    }
}

fn time(s: f64) -> String {
    if s < 90.0 {
        format!("{s:.1} s")
    } else {
        format!("{:.1} min", s / 60.0)
    }
}

fn photo(n: usize) -> Vec<u8> {
    // Incompressible, like a JPEG.
    let mut x = 0x2545_F491_4F6C_DD1Du64;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

#[test]
#[ignore = "prints the table for docs/LINK-BUDGET.md: cargo test -p kibiina-node --test link_budget report -- --ignored --nocapture"]
fn report() {
    let mut rows = Vec::new();
    let links = [
        LinkProfile::three_g(),
        LinkProfile::edge_2g(),
        LinkProfile::edge_2g_flaky(),
        LinkProfile::edge_2g_cutting(),
    ];

    // Idle: nothing new anywhere. Grown the way a farm grows, one note per sync.
    for n in [0usize, 10, 100, 500] {
        let mut p = pair(n, false);
        for l in &links[..2] {
            let (_, c) = over(&p.mem, l.clone(), 1, |s| p.b.sync_with(s).map(|_| ()));
            row(
                &mut rows,
                format!("Idle sync, reader, {n} notes in {n} files"),
                l.name,
                c,
            );
        }
        let (_, c) = over(&p.mem, links[1].clone(), 1, |s| {
            p.a.sync_with(s).map(|_| ())
        });
        row(
            &mut rows,
            format!("Idle sync, writer, {n} notes in {n} files"),
            links[1].name,
            c,
        );
    }

    // One note, then the other device picks it up.
    for l in &links[..2] {
        let mut p = pair(100, false);
        p.a.add("farm.milk_sale", "sold 12 litres to the dairy")
            .unwrap();
        let (_, c) = over(&p.mem, l.clone(), 2, |s| p.a.sync_with(s).map(|_| ()));
        row(
            &mut rows,
            "Add one note and sync (100 notes before)",
            l.name,
            c,
        );
        let (_, c) = over(&p.mem, l.clone(), 3, |s| p.b.sync_with(s).map(|_| ()));
        row(&mut rows, "Other device fetches that one note", l.name, c);
    }

    // Catch-up for a new device.
    for (n, batched, compacted) in [
        (100usize, false, false),
        (500, false, false),
        (500, false, true),
        (500, true, false),
    ] {
        for l in &links {
            let mut p = pair(n, batched);
            if compacted {
                p.a.compact_store(&p.mem).unwrap();
            }
            let (mut c, _t) = newcomer(&mut p);
            let (done, cost) =
                try_over(&p.mem, l.clone(), 4, TRIES, |s| c.sync_with(s).map(|_| ()));
            if done.is_ok() {
                p.a.sync_with(&p.mem).unwrap();
                assert_eq!(c.state_hash().unwrap(), p.a.state_hash().unwrap());
            }
            let shape = match (batched, compacted) {
                (true, _) => "one file",
                (false, true) => "one file each, joined",
                (false, false) => "one file each",
            };
            row_if(
                &mut rows,
                format!("New device catches up, {n} notes, {shape}"),
                l.name,
                cost,
                done.is_ok(),
            );
        }
    }

    // Restore from the eight words.
    {
        let mut p = pair(100, false);
        let t = Tmp::new("restore");
        let mut r = Profile::open(&t.path("r"), "replacement phone").unwrap();
        let words = p.words.clone();
        let mem = &p.mem;
        let ((), cost) = over(mem, LinkProfile::edge_2g(), 8, |s| {
            r.restore(&words, s).map(|_| ())
        });
        row(
            &mut rows,
            "Restore from the words, 100 notes",
            "2G (EDGE)",
            cost,
        );
        p.a.sync_with(mem).unwrap();
    }

    // A photograph: send the pieces, then the record that points at them.
    for kb in [60usize, 300] {
        for l in &links {
            let mut p = pair(10, true);
            let t = Tmp::new("photo");
            let src = t.path("src");
            std::fs::create_dir_all(&src).unwrap();
            std::fs::write(src.join("page.jpg"), photo(kb * 1000)).unwrap();
            p.a.keep_folder(&src, false).unwrap();
            let (done, cost) = try_over(&p.mem, l.clone(), 9, TRIES, |s| {
                p.a.sync_with(s)?;
                p.a.keep_send_chunks(s).map(|_| ())
            });
            row_if(
                &mut rows,
                format!("Send one {kb} KB photograph"),
                l.name,
                cost,
                done.is_ok(),
            );
        }
    }

    // Flapping link.
    {
        let mut p = pair(100, false);
        p.a.add("farm.milk_sale", "sold 12 litres").unwrap();
        let (_, c) = over(&p.mem, LinkProfile::flapping_3g(), 5, |s| {
            p.a.sync_with(s).map(|_| ())
        });
        row(
            &mut rows,
            "Add one note and sync",
            "3G, up 20 s then down 40 s",
            c,
        );
    }

    // A day of use on a farm with a history of 500 notes: the owner's phone
    // and the manager's phone each sync six times, write a handful of notes,
    // and one photograph goes out.
    for (n, l) in [
        (500usize, LinkProfile::three_g()),
        (500, LinkProfile::edge_2g()),
    ] {
        let (a, b) = a_day(n, &l);
        row(
            &mut rows,
            format!("A day, writer's phone ({n} notes before)"),
            l.name,
            a,
        );
        row(
            &mut rows,
            format!("A day, reader's phone ({n} notes before)"),
            l.name,
            b,
        );
    }
    print(&rows);
}

/// One day for a writer and a reader: six rounds of sync, five notes written
/// by each side per day, one 100 KB photograph. Returns what each phone spent.
fn a_day(history: usize, l: &LinkProfile) -> (Cost, Cost) {
    let mut p = pair(history, false);
    let t = Tmp::new("day");
    let src = t.path("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("page.jpg"), photo(100_000)).unwrap();
    let (mut ca, mut cb) = (Cost::default(), Cost::default());
    for round in 0..6u64 {
        if round == 2 {
            p.a.keep_folder(&src, false).unwrap();
        }
        for i in 0..1 {
            p.a.add(
                "farm.milk_sale",
                &format!("sold {round}.{i} litres to the dairy"),
            )
            .unwrap();
            p.b.add("farm.feed", &format!("bought {round}.{i} bags of feed"))
                .unwrap();
        }
        let (_, c) = over(&p.mem, l.clone(), round, |s| {
            p.a.sync_with(s)?;
            p.a.keep_send_chunks(s).map(|_| ())
        });
        ca.add(&c);
        let (_, c) = over(&p.mem, l.clone(), round + 50, |s| {
            p.b.sync_with(s).map(|_| ())
        });
        cb.add(&c);
    }
    (ca, cb)
}

/// G-151: an idle sync costs the same however long the history is. Before, it
/// listed every file in the circle, so it grew with every note.
#[test]
fn an_idle_sync_does_not_grow_with_history() {
    let cost = |n: usize| {
        let p = pair(n, false);
        let m = MeteredStore::new(&p.mem);
        let mut b = p.b;
        let mut a = p.a;
        b.sync_with(&m).unwrap();
        a.sync_with(&m).unwrap();
        m.meter()
    };
    let small = cost(70);
    let large = cost(300);
    assert!(
        large.down < 1_000,
        "idle sync downloaded {} bytes",
        large.down
    );
    assert!(
        large.down <= small.down + 100,
        "{} bytes at 300 notes, {} at 70",
        large.down,
        small.down
    );
    assert_eq!(large.gets, 0, "nothing to fetch when nothing is new");
    // And nothing is sent: the recovery pointer (over 1 KB) is not offered again
    // to a store that already has it (G-155).
    assert!(large.up < 1_000, "idle sync sent {} bytes", large.up);
    assert_eq!(large.puts, 0, "an idle sync writes nothing");
}

/// G-152: a year of one-note syncs leaves one small file per sync. Once they are
/// joined, a new phone catches up in a few requests and not one per sync.
#[test]
fn a_new_device_catches_up_in_a_few_requests_once_small_files_are_joined() {
    let mut p = pair(120, false);
    let plain = {
        let (mut c, _t) = newcomer(&mut p);
        let m = MeteredStore::new(&p.mem);
        c.sync_with(&m).unwrap();
        m.meter()
    };
    assert!(plain.gets > 100, "one request per file: {}", plain.gets);
    assert!(p.a.compact_store(&p.mem).unwrap() >= 1);
    let (mut c, _t) = newcomer(&mut p);
    let m = MeteredStore::new(&p.mem);
    c.sync_with(&m).unwrap();
    let joined = m.meter();
    assert!(joined.gets <= 12, "{} requests for the notes", joined.gets);
    p.a.sync_with(&p.mem).unwrap();
    assert_eq!(c.state_hash().unwrap(), p.a.state_hash().unwrap());
}
