//! `kibiina db`: keep an app's database in the circle, and move it to another
//! device when its home is gone (ADR-0071, docs/DATABASES.md).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::SystemTime;

use kibiina_core::hex;
use kibiina_core::ids::DeviceId;
use kibiina_node::Profile;
use kibiina_node::db::{
    Database, DbKept, Snapshot, Source, check_db_name, check_sqlite, copy_sqlite,
    refuse_to_write_over,
};
use kibiina_sync::BlindStore;

use super::{Args, friendly, hub, kept, sync_every, sync_once, sync_roads};

const USAGE: &str = "kibiina db keep <name> --sqlite <file> [--every <seconds>]
kibiina db keep <name> [--every <seconds>] -- <command that prints a dump>
kibiina db list [<name>]
kibiina db check <name>                     (the restore drill)
kibiina db restore <name> <new file> [--version <id>]
kibiina db take <name> <new file>           (move its home to this device)";

fn e(x: kibiina_core::Error) -> String {
    friendly::plain(&x)
}

/// Where the live database is read from.
enum From {
    Sqlite(PathBuf),
    Command(Vec<String>),
}

/// A folder for a plain copy on its way in or out, removed with what is in it.
/// It is inside the home, which only this account can read.
struct Scratch(PathBuf);

impl Scratch {
    fn new(home: &Path) -> Result<Self, String> {
        let dir = home.join("db-tmp").join(std::process::id().to_string());
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).map_err(|x| x.to_string())?;
        friendly::make_home_private(&dir)?;
        Ok(Self(dir))
    }

    fn file(&self) -> PathBuf {
        let at = self.0.join("copy");
        for tail in ["copy", "copy-wal", "copy-shm", "copy-journal"] {
            let _ = fs::remove_file(self.0.join(tail));
        }
        at
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn run(p: &mut Profile, home: &Path, a: &Args) -> Result<(), String> {
    let word = |n: usize, what: &str| {
        a.positional
            .get(n)
            .map(String::as_str)
            .ok_or_else(|| format!("missing {what}\n{USAGE}"))
    };
    match a.positional.first().map(String::as_str) {
        Some("keep") => keep(p, home, word(1, "a name")?, a),
        Some("list") => list(p, a.positional.get(1).map(String::as_str)),
        Some("check") => check(p, home, word(1, "a name")?),
        Some("restore") => restore(
            p,
            home,
            word(1, "a name")?,
            Path::new(word(2, "the new file")?),
            a.app_opts
                .iter()
                .find(|(k, _)| k == "--version")
                .map(|(_, v)| v.as_str()),
        ),
        Some("take") => take(
            p,
            home,
            word(1, "a name")?,
            Path::new(word(2, "the new file")?),
        ),
        None => {
            println!("{USAGE}");
            Ok(())
        }
        Some(other) => Err(format!("unknown db command {other:?}\n{USAGE}")),
    }
}

/// The size and time of a SQLite file and its write-ahead log, to tell without
/// reading it that nothing was written.
type Stamp = [Option<(u64, SystemTime)>; 2];

fn stamp(db: &Path) -> Stamp {
    let of = |p: &Path| {
        let m = fs::metadata(p).ok()?;
        Some((m.len(), m.modified().ok()?))
    };
    let mut wal = db.as_os_str().to_owned();
    wal.push("-wal");
    [of(db), of(Path::new(&wal))]
}

/// One snapshot of the live database, kept if anything changed.
fn keep_once(
    p: &mut Profile,
    scratch: &Scratch,
    name: &str,
    from: &From,
) -> Result<DbKept, String> {
    // A database this device may not keep is not worth copying first.
    if let Some(d) = p.database(name).map_err(e)?
        && d.home != p.device_id()
    {
        return Err(moved(p, &d));
    }
    let copy = scratch.file();
    let source = match from {
        From::Sqlite(live) => {
            copy_sqlite(live, &copy).map_err(e)?;
            Source::Sqlite
        }
        From::Command(words) => {
            dump(words, &copy)?;
            Source::Dump
        }
    };
    let done = p.db_keep(name, &copy, source).map_err(e);
    let _ = scratch.file(); // the plain copy does not stay
    done
}

/// Run the command and put what it prints in `to`. A failed or silent run is
/// not a database.
fn dump(words: &[String], to: &Path) -> Result<(), String> {
    let (program, rest) = words.split_first().ok_or("name a command after --")?;
    let out = fs::File::create(to).map_err(|x| x.to_string())?;
    let done = Command::new(program)
        .args(rest)
        .stdin(Stdio::null())
        .stdout(out)
        .status()
        .map_err(|x| format!("could not run {program}: {x}"))?;
    if !done.success() {
        return Err(format!(
            "{program} failed ({done}): nothing was kept from this run"
        ));
    }
    Ok(())
}

/// A dump command whose output differs on every run, even with no change.
fn never_the_same(words: &[String]) -> bool {
    words.iter().any(|w| w.contains("pg_dump"))
        && !words.iter().any(|w| w.contains("--restrict-key"))
}

fn say_kept(name: &str, k: DbKept) {
    match k {
        DbKept::Unchanged => println!("{name}: no change since the last snapshot."),
        DbKept::Written { total, new_bytes } => println!(
            "{name}: snapshot kept. The database is {}, about {} of it to send.",
            hub::human_bytes(total),
            hub::human_bytes(new_bytes)
        ),
    }
}

fn keep(p: &mut Profile, home: &Path, name: &str, a: &Args) -> Result<(), String> {
    check_db_name(name).map_err(e)?;
    let sqlite = a.app_opts.iter().find(|(k, _)| k == "--sqlite");
    let from = match (sqlite, a.rest.as_deref()) {
        (Some((_, file)), None) => {
            let file = PathBuf::from(file);
            if !file.is_file() {
                return Err(format!("there is no database at {}", file.display()));
            }
            From::Sqlite(file)
        }
        (None, Some(words)) if !words.is_empty() => From::Command(words.to_vec()),
        _ => {
            return Err(format!(
                "name one source: --sqlite <file>, or -- <command>\n{USAGE}"
            ));
        }
    };
    if let From::Command(words) = &from
        && never_the_same(words)
    {
        eprintln!(
            "kibiina: recent pg_dump writes a new random line each time, so every run looks changed. Add --restrict-key=<a long random word of your own> to it."
        );
    }
    let scratch = Scratch::new(home)?;
    let Some(secs) = a.every else {
        say_kept(name, keep_once(p, &scratch, name, &from)?);
        println!("Run `kibiina sync` to send it: until then it is only on this device.");
        return Ok(());
    };
    let mut seen: Option<Stamp> = None;
    sync_every(p, home, secs, &mut |p, roads| {
        // The sync just before this has heard of any move of the home.
        if let Some(d) = p.database(name).map_err(e)?
            && d.home != p.device_id()
        {
            return Err(moved(p, &d));
        }
        let now = match &from {
            From::Sqlite(live) => Some(stamp(live)),
            From::Command(_) => None,
        };
        if now.is_some() && now == seen {
            return Ok(());
        }
        match keep_once(p, &scratch, name, &from) {
            Ok(DbKept::Unchanged) => seen = now,
            Ok(written) => {
                seen = now;
                say_kept(name, written);
                if let Err(m) = sync_roads(p, roads) {
                    eprintln!("kibiina: not sent yet, trying again later: {m}");
                }
            }
            // The app may be restarting, or its server down: try again.
            Err(m) => eprintln!("kibiina: {name} was not kept this time: {m}"),
        }
        Ok(())
    })
}

fn who(d: &DeviceId, names: &BTreeMap<DeviceId, String>) -> String {
    match names.get(d) {
        Some(n) if !n.is_empty() => n.clone(),
        _ => super::short(d),
    }
}

fn moved(p: &Profile, d: &Database) -> String {
    format!(
        "the home of {} is now {}. This device does not keep it any more. Stop the app here: what it writes now is not part of {}. To move it back: kibiina db take {} <new file>",
        d.name,
        who(&d.home, &kept::names(p)),
        d.name,
        d.name
    )
}

/// `YYYY-MM-DD HH:MM` in UTC.
fn when(ms: u64) -> String {
    let minutes = ms / 60_000;
    format!(
        "{} {:02}:{:02} UTC",
        kept::date(ms),
        minutes / 60 % 24,
        minutes % 60
    )
}

fn id(s: &Snapshot) -> String {
    hex::encode(&s.id.0[..6])
}

fn find(p: &Profile, name: &str) -> Result<Database, String> {
    p.database(name).map_err(e)?.ok_or_else(|| {
        format!(
            "no database called {name} is kept here: `kibiina db list` (run `kibiina sync` first)"
        )
    })
}

fn list(p: &Profile, name: Option<&str>) -> Result<(), String> {
    let names = kept::names(p);
    let me = p.device_id();
    let through = p.sent_through().map_err(e)?;
    let unsent = |s: &Snapshot| s.author == me && s.seq > through;
    let home_of = |d: &Database| {
        let here = if d.home == me { " (this device)" } else { "" };
        format!("{}{here}", who(&d.home, &names))
    };
    let Some(name) = name else {
        let all = p.databases().map_err(e)?;
        if all.is_empty() {
            println!("No databases kept yet.");
            println!("{USAGE}");
            return Ok(());
        }
        for d in all {
            let newest = d.latest.as_ref().map_or("no snapshot yet".into(), |s| {
                let note = if unsent(s) { "  [not sent yet]" } else { "" };
                format!("{}, {}{note}", when(s.wall_ms), hub::human_bytes(s.total))
            });
            println!("{:<20} home: {}   newest: {newest}", d.name, home_of(&d));
        }
        return Ok(());
    };
    let d = find(p, name)?;
    println!("{name}, home: {}. Snapshots, newest first:", home_of(&d));
    for l in d.all.iter().rev() {
        let s = &l.snapshot;
        let mut note = String::new();
        if d.latest.as_ref().is_some_and(|n| n.id == s.id) {
            note.push_str("  (in use)");
        }
        if !l.counts {
            note.push_str("  (saved after the home had moved away: not used)");
        }
        if unsent(s) {
            note.push_str("  [not sent yet]");
        }
        println!(
            "  {}  {}  {:>10}  {}{note}",
            id(s),
            when(s.wall_ms),
            hub::human_bytes(s.total),
            who(&s.author, &names)
        );
    }
    Ok(())
}

/// Write a snapshot to `dest`, reading from the free roads before the paid one.
fn write_out(p: &Profile, home: &Path, s: &Snapshot, dest: &Path) -> Result<(), String> {
    let mut roads = hub::roads(p, home).unwrap_or_default();
    roads.sort_by_key(|r| r.stats.is_some());
    let stores: Vec<&dyn BlindStore> = roads.iter().map(|r| r.store.as_ref()).collect();
    if p.db_restore(s, &stores, dest).map_err(e)? {
        Ok(())
    } else {
        Err("its pieces are not all on this device or in the shared place yet. Run `kibiina sync` here, or on the device that kept it, then try again. Nothing was written".into())
    }
}

fn after_restore(s: &Snapshot, dest: &Path) -> String {
    match s.source {
        Source::Sqlite => format!("{} is a SQLite database, ready to use.", dest.display()),
        Source::Dump => format!(
            "{} is the dump as it was printed. Load it into an empty database (for Postgres plain dumps: psql -v ON_ERROR_STOP=1 -d <new database> -f {}).",
            dest.display(),
            dest.display()
        ),
    }
}

fn restore(
    p: &Profile,
    home: &Path,
    name: &str,
    dest: &Path,
    version: Option<&str>,
) -> Result<(), String> {
    let d = find(p, name)?;
    let s = match version {
        None => d.latest.clone().ok_or("no snapshot has arrived yet")?,
        Some(v) => {
            let mut found = d
                .all
                .iter()
                .filter(|l| !v.is_empty() && hex::encode(&l.snapshot.id.0).starts_with(v));
            match (found.next(), found.next()) {
                (Some(l), None) => l.snapshot.clone(),
                _ => {
                    return Err(format!(
                        "no single snapshot starts with {v}: `kibiina db list {name}`"
                    ));
                }
            }
        }
    };
    write_out(p, home, &s, dest)?;
    println!(
        "Restored {name} as it was at {}. {}",
        when(s.wall_ms),
        after_restore(&s, dest)
    );
    println!("This did not move its home.");
    Ok(())
}

fn check(p: &Profile, home: &Path, name: &str) -> Result<(), String> {
    let d = find(p, name)?;
    let s = d.latest.clone().ok_or("no snapshot has arrived yet")?;
    let scratch = Scratch::new(home)?;
    let copy = scratch.file();
    write_out(p, home, &s, &copy)?;
    if s.source == Source::Sqlite {
        check_sqlite(&copy).map_err(e)?;
    }
    println!(
        "Restore drill passed for {name}: {}, as it was at {}.",
        hub::human_bytes(s.total),
        when(s.wall_ms)
    );
    if s.source == Source::Dump {
        println!(
            "The bytes are the ones that were kept. To prove the dump loads, restore it and load it into an empty database."
        );
    }
    Ok(())
}

fn take(p: &mut Profile, home: &Path, name: &str, dest: &Path) -> Result<(), String> {
    refuse_to_write_over(dest).map_err(e)?;
    // Hear the newest first. The old home may be gone, and that is no bar.
    if let Err(m) = sync_once(p, home) {
        eprintln!("kibiina: could not sync first ({m}). Using what this device already holds.");
    }
    let d = find(p, name)?;
    if d.home == p.device_id() {
        return Err(format!(
            "this device is already the home of {name}. For a copy: kibiina db restore {name} <new file>"
        ));
    }
    let s = d.latest.clone().ok_or("no snapshot has arrived yet")?;
    // Restore before claiming, so the new home holds what it carries on from.
    write_out(p, home, &s, dest)?;
    p.db_take(name, &s).map_err(e)?;
    println!(
        "This device is now the home of {name}, from the snapshot of {}. Anything the old home saved after that is not in it.",
        when(s.wall_ms)
    );
    println!("{}", after_restore(&s, dest));
    if let Err(m) = sync_once(p, home) {
        eprintln!("kibiina: the move is not sent yet ({m}). Run `kibiina sync` soon.");
    }
    println!("Now point the app at it, and keep it: kibiina db keep {name} ... --every 300");
    Ok(())
}
