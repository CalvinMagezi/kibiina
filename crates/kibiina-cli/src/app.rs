//! `kibiina app`: host an app in a circle (docs/APP_DELIVERY.md). A thin layer
//! over `kibiina_node::app`. Most verbs need no circle: a release can be made
//! on one machine, carried by any road and installed on another.

use std::path::{Path, PathBuf};

use kibiina_core::hex;
use kibiina_crypto::OsEntropy;
use kibiina_node::Profile;
use kibiina_node::app::keys::MAX_CHANGES;
use kibiina_node::app::serve::{Server, choose_port, remember_port, remembered_port};
use kibiina_node::app::{
    Applied, Carried, Installer, KeyChange, Outcome, PackInput, Refusal, ReleaseKey, SpareKey,
    UpdateReport, find_secrets, pack, parse_fingerprint, promises_to_confirm, read_folder,
    show_fingerprint,
};

use super::{Args, fetch, friendly, hub};

const KEY_MAGIC: &str = "kibiina-app-key/2";
/// Key files from before spare keys (ADR-0044).
const OLD_KEY_MAGIC: &str = "kibiina-app-key/1";
const MISSED: &str =
    "Note: at least one release between the one you had and this one never reached this device.";

fn opt<'a>(a: &'a Args, name: &str) -> Option<&'a str> {
    a.app_opts
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

fn need_opt<'a>(a: &'a Args, name: &str, what: &str) -> Result<&'a str, String> {
    opt(a, name).ok_or_else(|| format!("missing {name} <{what}>"))
}

fn verb(a: &Args) -> &str {
    a.positional.first().map_or("", String::as_str)
}

/// The verbs that run with no circle on this device.
pub fn needs_no_circle(a: &Args) -> bool {
    !matches!(verb(a), "put" | "update" | "share-publisher")
}

fn read_key(path: &Path) -> Result<ReleaseKey, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("could not read the key file {}: {e}", path.display()))?;
    parse_key(&text)
}

fn parse_key(text: &str) -> Result<ReleaseKey, String> {
    let damaged = || "the key file is damaged".to_string();
    let mut lines = text.lines();
    match lines.next() {
        Some(KEY_MAGIC) => {}
        Some(OLD_KEY_MAGIC) => {
            return Err("that key file was made before spare keys. Make a new one with `kibiina app key new`".into());
        }
        _ => return Err("that file is not a kibiina app key".into()),
    }
    let mut hash = || hex::decode_array::<32>(lines.next()?.trim()).ok();
    let seed = hash().ok_or_else(damaged)?;
    let spare = hash().ok_or_else(damaged)?;
    let changes = lines
        .filter(|l| !l.trim().is_empty())
        .map(|l| KeyChange::decode(&hex::decode(l.trim()).ok()?).ok())
        .collect::<Option<Vec<_>>>()
        .ok_or_else(damaged)?;
    let key = ReleaseKey::new(seed, spare, changes);
    leads_to(key.changes(), key.identity().fingerprint())
        .then_some(key)
        .ok_or_else(damaged)
}

fn key_text(key: &ReleaseKey) -> String {
    let mut text = format!(
        "{KEY_MAGIC}\n{}\n{}\n",
        hex::encode(key.seed()),
        hex::encode(key.spare())
    );
    for c in key.changes() {
        text.push_str(&hex::encode(&c.encode()));
        text.push('\n');
    }
    text
}

fn read_spare(show: bool) -> Result<SpareKey, String> {
    let words = super::read_secret(show, "24", |s| SpareKey::from_words(s).map(|_| ()))?;
    SpareKey::from_words(&words)
}

/// The 24 words, numbered, and what to do with them.
fn show_spare(spare: &SpareKey) {
    println!("The spare key, on 24 words. They are shown now and kept nowhere:");
    println!();
    for (row, four) in spare.words().chunks(4).enumerate() {
        let line: String = four
            .iter()
            .enumerate()
            .map(|(i, w)| format!("{:>2}. {w:<10}", row * 4 + i + 1))
            .collect();
        println!("  {}", line.trim_end());
    }
    println!();
    println!("1. Write them on two papers, with their numbers. Seal them.");
    println!("2. Keep the papers in two different buildings. No photo, no file, no message.");
}

/// The changes must be signed and lead, one to the next, to this key.
fn leads_to(changes: &[KeyChange], fingerprint: [u8; 32]) -> bool {
    changes.iter().all(KeyChange::verify)
        && changes.windows(2).all(|w| w[0].to_pin() == w[1].from_pin())
        && changes.last().is_none_or(|c| c.to_pin() == fingerprint)
}

/// The spare signs itself in as the working key and a new spare is made.
fn change_key(a: &Args, from: &str) -> Result<(), String> {
    let e = |e: kibiina_core::Error| friendly::plain(&e);
    let out = a.out.clone().ok_or("missing --out <new key file>")?;
    let apps = a
        .app_opts
        .iter()
        .filter(|(k, _)| k == "--last-good")
        .map(|(_, v)| {
            v.split_once('=')
                .and_then(|(app, n)| Some((app.to_string(), n.parse::<u64>().ok()?)))
                .ok_or_else(|| "--last-good is <app>=<version>, for example dairy=12".to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    if apps.is_empty() {
        return Err("say which versions are still good: --last-good <app>=<version>, once for every app this key publishes".into());
    }
    // The old key file, or any release it signed (if the key file is lost).
    let bytes = std::fs::read(from).map_err(|x| format!("could not read {from}: {x}"))?;
    let (old_keys, committed, mut changes) = if bytes.starts_with(b"kibiina-app-key/") {
        let key = parse_key(&String::from_utf8(bytes).map_err(|_| "the key file is damaged")?)?;
        (
            key.identity().keys_hash(),
            *key.spare(),
            key.changes().to_vec(),
        )
    } else {
        let c = Carried::decode(&bytes).map_err(e)?;
        let opened = c
            .release
            .open()
            .map_err(e)?
            .ok_or("that release is damaged: a signature does not verify")?;
        if !leads_to(&c.changes, opened.identity.fingerprint()) {
            return Err("the key changes in that release are damaged: use one you packed".into());
        }
        (
            opened.identity.keys_hash(),
            opened.identity.spare,
            c.changes,
        )
    };
    if changes.len() >= MAX_CHANGES {
        return Err("this key has been changed as often as a release can carry".into());
    }
    if out.exists() {
        return Err(format!("{} exists already", out.display()));
    }
    let spare = read_spare(a.show)?;
    if spare.keys_hash() != committed {
        return Err("those words are not the spare of that key. Nothing was made".into());
    }
    let next = SpareKey::generate(&OsEntropy);
    let change =
        KeyChange::sign(&spare, old_keys, next.keys_hash(), &apps, &OsEntropy).map_err(e)?;
    changes.push(change.clone());
    let key = ReleaseKey::from_spare(&spare, next.keys_hash(), changes);
    let statement = PathBuf::from(format!("{}.kibkey", out.display()));
    write_private(&out, &key_text(&key))?;
    std::fs::write(&statement, change.encode()).map_err(|x| x.to_string())?;
    println!("Changed keys. The new key file is {}.", out.display());
    println!(
        "The key change is in {}. Send it to every farm: `kibiina app put` or `app install`. Releases made with the new key carry it too.",
        statement.display()
    );
    println!(
        "New fingerprint, for phones installed from now on: {}",
        show_fingerprint(&key.identity().fingerprint())
    );
    for (app, last_good) in &change.apps {
        println!(
            "  {app}: versions above {last_good} from the old key stop running. Number the next release above {last_good}."
        );
    }
    println!(
        "Run this once. A second run from the old file makes a second, different change, and phones cannot tell which to follow. Destroy the old key file and the old words."
    );
    println!();
    show_spare(&next);
    println!(
        "3. Check the paper: kibiina app key check {}",
        out.display()
    );
    Ok(())
}

fn say_applied(app: &str, a: &Applied) {
    if a.forked {
        println!(
            "Warning: the publisher of {app} signed two different key changes. This device kept the key it had. Tell the publisher."
        );
    }
    let Some(m) = &a.moved else { return };
    println!(
        "The publisher of {app} changed keys. This device now trusts {}.",
        show_fingerprint(&m.to)
    );
    if let Some(v) = m.took_out {
        println!(
            "Version {v} was taken out: nothing above version {} from the old key counts.",
            m.last_good
        );
        match m.runs {
            Some(v) => println!("Version {v} runs again."),
            None => println!("No version is installed until the next update."),
        }
    }
}

/// `app install` of a key change file: every app here that it names.
fn install_change(home: &Path, change: &KeyChange) -> Result<(), String> {
    if !change.verify() {
        return Err("the key change is damaged or forged: a signature does not verify".into());
    }
    let apps = home.join("apps");
    let mut moved = false;
    for (name, _) in &change.apps {
        if !apps.join(name).is_dir() {
            continue;
        }
        let inst = Installer::open(&apps, name).map_err(|x| x.to_string())?;
        let applied = inst
            .apply_changes(std::slice::from_ref(change))
            .map_err(|x| x.to_string())?;
        moved |= applied.moved.is_some();
        say_applied(name, &applied);
    }
    if !moved {
        println!("Nothing changed: no app here trusts the key this change replaces.");
    }
    Ok(())
}

#[cfg(unix)]
fn write_private(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| {
            format!(
                "could not make {} (it must not exist yet): {e}",
                path.display()
            )
        })?;
    f.write_all(text.as_bytes()).map_err(|e| e.to_string())
}

#[cfg(not(unix))]
fn write_private(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| {
            format!(
                "could not make {} (it must not exist yet): {e}",
                path.display()
            )
        })?;
    f.write_all(text.as_bytes()).map_err(|e| e.to_string())
}

fn pin_arg(a: &Args) -> Result<Option<[u8; 32]>, String> {
    a.pin
        .as_deref()
        .map(|t| {
            parse_fingerprint(t)
                .map_err(|_| "--pin is the 64 characters `kibiina app key show` prints".to_string())
        })
        .transpose()
}

fn installer(home: &Path, a: &Args) -> Result<Installer, String> {
    let name = need_opt(a, "--app", "app name")?;
    Installer::open(&home.join("apps"), name).map_err(|e| e.to_string())
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

pub fn run_offline(home: &Path, a: &Args) -> Result<(), String> {
    let e = |e: kibiina_core::Error| friendly::plain(&e);
    let arg = |n: usize, what: &str| {
        a.positional
            .get(n)
            .cloned()
            .ok_or_else(|| format!("missing {what}; try `kibiina app` for the list"))
    };
    match verb(a) {
        "key" => {
            match arg(1, "new, show, check or change")?.as_str() {
                "new" => {
                    let path = PathBuf::from(arg(2, "a file to keep the key in")?);
                    let (key, spare) = ReleaseKey::generate(&OsEntropy);
                    write_private(&path, &key_text(&key))?;
                    println!("Made the publisher key in {}.", path.display());
                    println!(
                        "Its fingerprint: {}",
                        show_fingerprint(&key.identity().fingerprint())
                    );
                    println!(
                        "Keep the file offline and keep a second copy somewhere else. Whoever holds it can put code on every phone that trusts this fingerprint."
                    );
                    println!(
                        "Give the fingerprint to each person who installs, by a road that is not the release itself."
                    );
                    println!();
                    show_spare(&spare);
                    println!(
                        "3. Check the paper: kibiina app key check {}",
                        path.display()
                    );
                    println!(
                        "If the key file is lost or stolen, these words change every phone to a new key. If both are lost, each phone needs a visit."
                    );
                    Ok(())
                }
                "check" => {
                    let key = read_key(Path::new(&arg(2, "the key file")?))?;
                    if read_spare(a.show)?.keys_hash() != *key.spare() {
                        return Err("these words are NOT the spare of that key. Check the paper word by word".into());
                    }
                    println!("These words are the spare of that key.");
                    Ok(())
                }
                "change" => change_key(a, &arg(2, "the old key file or a release it signed")?),
                "show" => {
                    let key = read_key(Path::new(&arg(2, "the key file")?))?;
                    println!("{}", show_fingerprint(&key.identity().fingerprint()));
                    Ok(())
                }
                _ => Err("app key new <file>, show <file>, check <file> or change <file>".into()),
            }
        }
        "pack" => {
            let folder = arg(1, "the folder with the app")?;
            let key = read_key(Path::new(need_opt(a, "--key", "key file")?))?;
            let app = need_opt(a, "--app", "app name")?;
            let version: u64 = need_opt(a, "--version", "number")?.parse().map_err(|_| {
                "--version is a whole number, higher than the last release".to_string()
            })?;
            let out = a.out.clone().ok_or("missing --out <file to write>")?;
            let prev = opt(a, "--prev")
                .map(|t| {
                    hex::decode_array::<32>(t.trim()).map_err(|_| {
                        "--prev is the release id printed by the last pack".to_string()
                    })
                })
                .transpose()?;
            let (files, skipped) = read_folder(Path::new(&folder)).map_err(e)?;
            let secrets = find_secrets(&files, &a.allow_secrets);
            if !secrets.is_empty() {
                for (path, why) in &secrets {
                    println!("  {path}: {why}");
                }
                return Err("nothing was made. A release is public: every phone gets a copy and anyone holding the file can read it. Take these out of the folder, or, if you are sure one is not a secret, add --allow-secret <path>".into());
            }
            let entry = opt(a, "--entry").unwrap_or("index.html");
            let promises = files
                .iter()
                .any(|(p, b)| p == entry && promises_to_confirm(b));
            let c = pack(
                &key,
                &PackInput {
                    app,
                    version,
                    created_ms: now_ms(),
                    prev,
                    entry,
                    allow_secrets: &a.allow_secrets,
                },
                files,
                &OsEntropy,
            )
            .map_err(e)?;
            let opened = c
                .release
                .open()
                .map_err(e)?
                .ok_or("the release did not verify after signing")?;
            std::fs::write(&out, c.encode()).map_err(|x| x.to_string())?;
            println!(
                "Made {}: {app} version {version}, {} files, {} bytes of app, {} bytes in the file.",
                out.display(),
                opened.manifest.files.len(),
                opened.manifest.total_bytes(),
                c.encode().len()
            );
            println!(
                "Release id (give it to the next pack as --prev): {}",
                hex::encode(&opened.id)
            );
            for (path, why) in &skipped {
                println!("  left out: {path} ({why})");
            }
            if key
                .changes()
                .last()
                .is_some_and(|c| c.last_good(app).is_none())
            {
                println!(
                    "Note: the last key change does not name {app}. Phones that had it before that change will refuse this release."
                );
            }
            if !promises {
                println!(
                    "Note: {entry} does not say when it has started, so a phone cannot put a broken version of it aside by itself. If an earlier release did say so, phones will put this one aside. See docs/APP_DELIVERY.md, \"Writing an app for this\"."
                );
            }
            Ok(())
        }
        "install" => {
            let bytes = std::fs::read(arg(1, "the app file")?).map_err(|x| x.to_string())?;
            if KeyChange::looks_like(&bytes) {
                return install_change(home, &KeyChange::decode(&bytes).map_err(e)?);
            }
            let c = Carried::decode(&bytes).map_err(e)?;
            let opened = c
                .release
                .open()
                .map_err(e)?
                .ok_or("the release is damaged or forged: a signature does not verify")?;
            let name = opened.manifest.app.clone();
            let inst = Installer::open(&home.join("apps"), &name).map_err(|x| x.to_string())?;
            if inst.pin().is_none() && a.pin.is_none() {
                println!(
                    "This app is signed by {}.",
                    show_fingerprint(&opened.identity.fingerprint())
                );
            }
            say_applied(
                &name,
                &inst.apply_changes(&c.changes).map_err(|x| x.to_string())?,
            );
            let s = inst
                .install_carried(&c, pin_arg(a)?)
                .map_err(|x| x.to_string())?;
            println!("{name} is now at version {}.", s.version);
            if s.missed {
                println!("{MISSED}");
            }
            Ok(())
        }
        "status" => {
            let root = home.join("apps");
            let mut any = false;
            let Ok(dir) = std::fs::read_dir(&root) else {
                println!("No apps on this device.");
                return Ok(());
            };
            let mut names: Vec<String> = dir
                .flatten()
                .filter_map(|d| d.file_name().into_string().ok())
                .collect();
            names.sort();
            for name in names {
                if opt(a, "--app").is_some_and(|w| w != name) {
                    continue;
                }
                let Ok(inst) = Installer::open(&root, &name) else {
                    continue;
                };
                any = true;
                match inst.current() {
                    Ok(Some(i)) => println!(
                        "{name}: version {}{}. Publisher {}.",
                        i.opened.manifest.version,
                        match inst.previous() {
                            Ok(Some(p)) => format!(
                                " (version {} is kept to go back to)",
                                p.opened.manifest.version
                            ),
                            _ => String::new(),
                        },
                        show_fingerprint(&inst.pin().unwrap_or_default())
                    ),
                    Ok(None) => println!("{name}: nothing installed yet."),
                    Err(x) => println!("{name}: PROBLEM: {x}"),
                }
                if let Some(v) = inst.taken_out() {
                    println!(
                        "  version {v} was taken out when the publisher changed keys. Update the app."
                    );
                }
                if inst
                    .current()
                    .ok()
                    .flatten()
                    .is_some_and(|i| Some(i.opened.identity.fingerprint()) != inst.pin())
                {
                    println!("  this version was signed with the publisher's earlier key.");
                }
                if let Ok(Some(v)) = inst.failed_to_start() {
                    println!(
                        "  version {v} did not start on this device and was put aside. Tell the publisher."
                    );
                }
            }
            if !any {
                println!("No apps on this device.");
            }
            Ok(())
        }
        "rollback" => {
            let s = installer(home, a)?.rollback().map_err(|x| x.to_string())?;
            println!(
                "Went back to version {}. Version {} is put aside until a newer one comes.",
                s.version,
                s.was.unwrap_or(0)
            );
            Ok(())
        }
        "clean" => {
            let c = installer(home, a)?.clean().map_err(|x| x.to_string())?;
            println!("Removed {} files, {} bytes.", c.files, c.bytes);
            Ok(())
        }
        "serve" => {
            let inst = installer(home, a)?;
            let apps = home.join("apps");
            let asked: Option<u16> = opt(a, "--port")
                .map(|p| p.parse().map_err(|_| "--port is a number"))
                .transpose()?;
            let port = choose_port(&apps, inst.app(), asked).map_err(|x| x.to_string())?;
            let before = remembered_port(&apps, inst.app());
            let srv = Server::start(apps.clone(), inst.app(), port).map_err(|x| {
                format!("could not listen on port {port}: {x}. It may be running already")
            })?;
            let port = srv.addr().port();
            if let Some(old) = before.filter(|old| *old != port) {
                println!(
                    "Note: this app was on port {old}. The browser takes port {port} for a different site, so what the app saved there stays there."
                );
            }
            remember_port(&apps, inst.app(), port).map_err(|x| x.to_string())?;
            println!(
                "Open http://localhost:{} in the browser on this device. Only this device can reach it. Press Ctrl-C to stop.",
                srv.addr().port()
            );
            srv.wait();
            Ok(())
        }
        "" => {
            println!("kibiina app key new <file> | key show <file> | key check <file> [--show]");
            println!(
                "kibiina app key change <old key file or release> --last-good APP=N --out <new key file> [--show]"
            );
            println!(
                "kibiina app pack <folder> --app NAME --version N --key FILE --out FILE [--entry index.html] [--prev ID] [--allow-secret PATH]"
            );
            println!(
                "kibiina app put <file>                  (in a circle: send a release or key change)"
            );
            println!("kibiina app install <file> [--pin FP]    (from a file, any road)");
            println!("kibiina app update --app NAME [--pin FP] (from the circle)");
            println!("kibiina app share-publisher --app NAME   (admin: so joiners need no --pin)");
            println!("kibiina app status | rollback | clean | serve --app NAME [--port N]");
            Ok(())
        }
        other => Err(format!("unknown app command {other:?}; try `kibiina app`")),
    }
}

pub fn run_circle(p: &mut Profile, home: &Path, a: &Args) -> Result<(), String> {
    let e = |e: kibiina_core::Error| friendly::plain(&e);
    match verb(a) {
        "put" => {
            let file = a.positional.get(1).ok_or("missing the app file")?;
            let bytes = std::fs::read(file).map_err(|x| x.to_string())?;
            if KeyChange::looks_like(&bytes) {
                p.app_put_change(&KeyChange::decode(&bytes).map_err(e)?)
                    .map_err(e)?;
                println!("Put the publisher's key change in the circle.");
                println!("Run `kibiina sync` to send it. Phones check it before they follow it.");
                return Ok(());
            }
            let c = Carried::decode(&bytes).map_err(e)?;
            p.app_put(&c).map_err(e)?;
            let m = c.release.open().map_err(e)?.map(|o| o.manifest);
            if let Some(m) = m {
                println!("Put {} version {} in the circle.", m.app, m.version);
            }
            println!(
                "Run `kibiina sync` to send it. Phones check the publisher before they take it."
            );
            Ok(())
        }
        "share-publisher" => {
            let inst = installer(home, a)?;
            let pin = p.app_share_pin(&inst).map_err(e)?;
            println!(
                "The circle now knows that {} is published by {}.",
                inst.app(),
                show_fingerprint(&pin)
            );
            println!(
                "Run `kibiina sync`. Devices that have not installed {} can then run `kibiina app update --app {}` with no --pin.",
                inst.app(),
                inst.app()
            );
            Ok(())
        }
        "update" => {
            let inst = installer(home, a)?;
            let mut roads = hub::roads(p, home).unwrap_or_default();
            // The folder first: it costs no data. Then the hub for the rest.
            roads.sort_by_key(|r| r.stats.is_some());
            let pin = pin_arg(a)?;
            say_applied(
                inst.app(),
                &inst
                    .apply_changes(&p.app_changes().map_err(e)?)
                    .map_err(|x| x.to_string())?,
            );
            let mut roads = roads.iter().peekable();
            let r = loop {
                let road = roads.next();
                // Only a road that costs data is worth a word about size.
                let paid = road.is_some_and(|r| r.stats.is_some());
                let result = p.app_update_asking(
                    &inst,
                    road.map(|r| r.store.as_ref()),
                    pin,
                    &mut |needed| !paid || fetch::agree(needed, a.yes),
                );
                let more = roads.peek().is_some()
                    && matches!(
                        result,
                        Err(Refusal::Road(_))
                            | Ok(UpdateReport {
                                outcome: Outcome::Waiting { .. },
                                ..
                            })
                    );
                if !more {
                    break result.map_err(|x| x.to_string())?;
                }
            };
            if r.pin_from_circle {
                if let Some(pin) = inst.pin() {
                    println!(
                        "Publisher {}, as given by the person looking after this circle.",
                        show_fingerprint(&pin)
                    );
                }
            }
            if r.circle_names_another {
                println!(
                    "Warning: the person looking after this circle names another publisher for {}. Ask them before you trust this app.",
                    inst.app()
                );
            }
            match r.outcome {
                Outcome::UpToDate => println!("Up to date."),
                Outcome::Updated { from, to } => println!(
                    "{} is now at version {to}{}. {} bytes fetched, {} bytes already here.",
                    inst.app(),
                    from.map_or(String::new(), |f| format!(" (was {f})")),
                    r.fetched_bytes,
                    r.reused_bytes
                ),
                Outcome::Declined { version } => println!(
                    "Version {version} is there. Nothing was fetched. When you are ready: kibiina app update --app {} --yes",
                    inst.app()
                ),
                Outcome::Waiting { version, files } => println!(
                    "Version {version} is known but {files} file(s) have not arrived. Run `kibiina sync` and try again. Nothing was changed."
                ),
            }
            for why in &r.passed_over {
                println!("  passed over: {why}");
            }
            if r.missed {
                println!("{MISSED}");
            }
            Ok(())
        }
        _ => Err("unknown app command".into()),
    }
}
