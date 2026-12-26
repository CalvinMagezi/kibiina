//! `kibiina app`: host an app in a circle (docs/APP_DELIVERY.md). A thin layer
//! over `kibiina_node::app`. Most verbs need no circle: a release can be made
//! on one machine, carried by any road and installed on another.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kibiina_core::hex;
use kibiina_crypto::{OsEntropy, passlock};
use kibiina_node::Profile;
use kibiina_node::app::keyfile::{self, KeyFileError, leads_to};
use kibiina_node::app::keys::MAX_CHANGES;
use kibiina_node::app::release::Manifest;
use kibiina_node::app::rule::Rule;
use kibiina_node::app::serve::{Server, choose_port, remember_port, remembered_port};
use kibiina_node::app::{
    Applied, Carried, Installer, KeyChange, Outcome, PackInput, Refusal, ReleaseKey, SpareKey,
    UpdateReport, file_hash, find_secrets, pack, parse_fingerprint, promises_to_confirm,
    read_folder, show_fingerprint,
};

use super::{Args, fetch, friendly, hub};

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

/// The bytes of a key file, or of a release, but never more than `max`.
fn read_capped(path: &Path, max: usize) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let fail = |e| format!("could not read the key file {}: {e}", path.display());
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(fail)?
        .take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(fail)?;
    Ok(bytes)
}

fn key_file_error(e: KeyFileError, path: &Path) -> String {
    let file = path.display();
    match e {
        KeyFileError::NotAKeyFile => "that file is not a kibiina app key".into(),
        KeyFileError::BeforeSpareKeys => {
            "that key file was made before spare keys. Make a new one with `kibiina app key new`"
                .into()
        }
        KeyFileError::NotLocked => format!(
            "that key file has no passphrase, so nothing is signed with it. If it was only for tests, lock it: kibiina app key lock {file} --out <new file>. If it was meant to be real, make a new one: kibiina app key new"
        ),
        KeyFileError::WrongPassphraseOrChanged => {
            "wrong passphrase, or the file has been changed or damaged".into()
        }
        KeyFileError::Damaged => "the key file is damaged".into(),
    }
}

/// One line of the passphrase. At a keyboard it is never shown. From a pipe it
/// is the next line, before any words.
fn passphrase_line(prompt: &str) -> Result<String, String> {
    use std::io::{BufRead, IsTerminal, Read};
    let e = |e: std::io::Error| e.to_string();
    let line = if std::io::stdin().is_terminal() {
        eprintln!("{prompt} (it stays hidden as you type):");
        rpassword::read_password().map_err(e)?
    } else {
        let mut s = String::new();
        std::io::stdin()
            .lock()
            .take(1024)
            .read_line(&mut s)
            .map_err(e)?;
        // Never cut one short: the rest would be read as something else.
        if s.len() == 1024 && !s.ends_with('\n') {
            return Err("that passphrase is too long".into());
        }
        s
    };
    Ok(line.trim().to_string())
}

/// Ask for a passphrase for a new key file: twice at a keyboard, because a slip
/// nobody can see would lock the file for good.
fn new_passphrase() -> Result<String, String> {
    use std::io::IsTerminal;
    let at_keyboard = std::io::stdin().is_terminal();
    if at_keyboard {
        eprintln!(
            "Choose a passphrase for the key file: at least {} characters. Six or more unrelated words is good. Do not use the spare words.",
            keyfile::MIN_PASSPHRASE
        );
    }
    let mut tries = if at_keyboard { 3 } else { 1 };
    loop {
        tries -= 1;
        let first = passphrase_line("New passphrase")?;
        let why = match keyfile::check_new_passphrase(&first) {
            Err(why) => why,
            Ok(()) if !at_keyboard || passphrase_line("The same again")? == first => {
                return Ok(first);
            }
            Ok(()) => "the two were not the same",
        };
        if tries == 0 {
            return Err(format!("{why}. Nothing was made"));
        }
        eprintln!("{why}.");
    }
}

/// Open a locked key file, asking for its passphrase.
fn unlock(bytes: &[u8], path: &Path) -> Result<ReleaseKey, String> {
    use std::io::IsTerminal;
    // Do not ask for a passphrase for a file it could never open.
    keyfile::check_locked(bytes).map_err(|x| key_file_error(x, path))?;
    let mut tries = if std::io::stdin().is_terminal() { 3 } else { 1 };
    loop {
        tries -= 1;
        let passphrase = passphrase_line(&format!("Passphrase of {}", path.display()))?;
        match keyfile::open(bytes, &passphrase) {
            Err(x @ KeyFileError::WrongPassphraseOrChanged) if tries > 0 => {
                eprintln!("{}.", key_file_error(x, path));
            }
            other => return other.map_err(|x| key_file_error(x, path)),
        }
    }
}

fn read_key(path: &Path) -> Result<ReleaseKey, String> {
    unlock(&read_capped(path, keyfile::MAX_BYTES)?, path)
}

/// Write `key` to a new file, locked.
fn write_key(path: &Path, key: &ReleaseKey, passphrase: &str) -> Result<(), String> {
    let text = keyfile::lock(key, passphrase, passlock::PUBLISHER, &OsEntropy)
        .ok_or("the key file could not be locked")?;
    write_private(path, &text)
}

fn must_not_exist(path: &Path) -> Result<(), String> {
    if path.exists() {
        return Err(format!("{} exists already", path.display()));
    }
    Ok(())
}

/// Lock a key file made before the lock (ADR-0060), or give a locked one a new
/// passphrase. The key and its fingerprint stay the same.
fn lock_key(a: &Args, from: &Path) -> Result<(), String> {
    let out = a.out.clone().ok_or("missing --out <new key file>")?;
    must_not_exist(&out)?;
    let bytes = read_capped(from, keyfile::MAX_BYTES)?;
    let (key, was_open) = match keyfile::check_locked(&bytes) {
        Err(KeyFileError::NotLocked) => (
            keyfile::read_unlocked(&bytes).map_err(|x| key_file_error(x, from))?,
            true,
        ),
        _ => (unlock(&bytes, from)?, false),
    };
    write_key(&out, &key, &new_passphrase()?)?;
    println!(
        "Locked the key into {}. The fingerprint is the same:",
        out.display()
    );
    println!("{}", show_fingerprint(&key.identity().fingerprint()));
    println!(
        "Check that it opens (kibiina app key show {}), then delete {} and every copy of it.",
        out.display(),
        from.display()
    );
    if was_open {
        println!(
            "The old file had no passphrase. Deleting a file does not wipe the drive, so if this key was meant for real use, do not use it: make a new one."
        );
    } else {
        println!("Old copies still open with the old passphrase.");
    }
    Ok(())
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

/// Who else must approve a release, from `--witness <id>` (once each) and
/// `--need N`. `None` when neither was said, `Some(None)` for `--witness none`.
fn witness_flags(a: &Args) -> Result<Option<Option<Rule>>, String> {
    let named: Vec<&str> = a
        .app_opts
        .iter()
        .filter(|(k, _)| k == "--witness")
        .map(|(_, v)| v.trim())
        .collect();
    let need = opt(a, "--need");
    if named.is_empty() {
        return match need {
            Some(_) => Err("--need goes with --witness <id>, once for every witness".into()),
            None => Ok(None),
        };
    }
    if named == ["none"] && need.is_none() {
        return Ok(Some(None));
    }
    let witnesses = named
        .iter()
        .map(|w| {
            hex::decode_array::<32>(w).map_err(|_| {
                "--witness is the 64 characters `kibiina app key witness-id` prints".to_string()
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let need = match need {
        Some(n) => n
            .parse()
            .map_err(|_| "--need is how many witnesses must approve".to_string())?,
        None if witnesses.len() == 1 => 1,
        None => return Err("say how many of the witnesses must approve: --need <number>".into()),
    };
    Rule::new(need, witnesses)
        .map(|r| Some(Some(r)))
        .map_err(|e| friendly::plain(&e))
}

/// A witness who is the publisher, or their spare, protects nothing.
fn not_own_witness(rule: Option<&Rule>, own: &[[u8; 32]]) -> Result<(), String> {
    if rule.is_some_and(|r| r.witnesses().iter().any(|w| own.contains(w))) {
        return Err("the publisher cannot be their own witness. Name a key another person keeps. Nothing was made".into());
    }
    Ok(())
}

fn say_rule(rule: &Rule) {
    println!(
        "Each release needs {} of {} witnesses to approve it before any phone runs it (kibiina app approve).",
        rule.need(),
        rule.witnesses().len()
    );
}

/// Is the release exactly this folder? A witness who built or read the app says
/// so here, because a release cannot be tried before it is approved.
fn same_as(m: &Manifest, folder: &str) -> Result<(), String> {
    let (files, _) = read_folder(Path::new(folder)).map_err(|e| friendly::plain(&e))?;
    let mut here: BTreeMap<&str, [u8; 32]> = files
        .iter()
        .map(|(path, bytes)| (path.as_str(), file_hash(bytes)))
        .collect();
    let mut differ: Vec<&str> = m
        .files
        .iter()
        .filter(|f| here.remove(f.path.as_str()) != Some(f.hash))
        .map(|f| f.path.as_str())
        .collect();
    differ.extend(here.keys());
    if differ.is_empty() {
        return Ok(());
    }
    for path in differ {
        println!("  differs: {path}");
    }
    Err(format!(
        "the release is not the folder {folder}. Nothing was approved"
    ))
}

/// `app approve`: a witness's yes to one release.
fn approve(a: &Args, file: &str) -> Result<(), String> {
    let e = |e: kibiina_core::Error| friendly::plain(&e);
    let key_path = Path::new(need_opt(a, "--key", "key file")?);
    let out = a.out.clone().ok_or("missing --out <file to write>")?;
    let bytes = std::fs::read(file).map_err(|x| format!("could not read {file}: {x}"))?;
    let mut c = Carried::decode(&bytes).map_err(e)?;
    let opened = c
        .release
        .open_unapproved()
        .map_err(e)?
        .ok_or("the release is damaged or forged: a signature does not verify")?;
    let m = &opened.manifest;
    let Some(rule) = m.rule.clone() else {
        return Err("this release asks for no approval".into());
    };
    if let Some(folder) = opt(a, "--same-as") {
        same_as(m, folder)?;
        println!("The files are the same as in {folder}.");
    }
    println!(
        "{} version {}: {} files, {} bytes.",
        m.app,
        m.version,
        m.files.len(),
        m.total_bytes()
    );
    println!(
        "Publisher: {}",
        show_fingerprint(&opened.identity.fingerprint())
    );
    println!("Release id: {}", hex::encode(&opened.id));
    println!(
        "Approve only if the publisher told you this release id by another road, such as a call. If not, stop here."
    );
    let key = read_key(key_path)?;
    let approval = key.approve(&c.release, &OsEntropy).map_err(e)?;
    c.release.add_approval(approval);
    let have = rule.approvals(&c.release.manifest_bytes, &c.release.approvals);
    std::fs::write(&out, c.encode()).map_err(|x| x.to_string())?;
    println!(
        "Approved. {} now has {have} of the {} approvals it needs.",
        out.display(),
        rule.need()
    );
    if have < usize::from(rule.need()) {
        println!("Send it to the next witness.");
    }
    Ok(())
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
    must_not_exist(&out)?;
    // The old key file, or any release it signed (if the key file or its
    // passphrase is lost).
    let bytes = std::fs::read(from).map_err(|x| format!("could not read {from}: {x}"))?;
    let said = witness_flags(a)?;
    let (old_keys, committed, mut changes, old_rule) = if bytes
        .starts_with(keyfile::PREFIX.as_bytes())
    {
        let key = unlock(&bytes, Path::new(from))?;
        (
            key.identity().keys_hash(),
            *key.spare(),
            key.changes().to_vec(),
            key.rule().cloned(),
        )
    } else {
        let c = Carried::decode(&bytes).map_err(e)?;
        // Only who signed is wanted here, approved or not.
        let opened = c
            .release
            .open_unapproved()
            .map_err(e)?
            .ok_or("that release is damaged: a signature does not verify")?;
        if !leads_to(&c.changes, opened.identity.fingerprint()) {
            return Err("the key changes in that release are damaged: use one you packed".into());
        }
        (
            opened.identity.keys_hash(),
            opened.identity.spare,
            c.changes,
            opened.identity.rule,
        )
    };
    if changes.len() >= MAX_CHANGES {
        return Err("this key has been changed as often as a release can carry".into());
    }
    let passphrase = new_passphrase()?;
    let spare = read_spare(a.show)?;
    if spare.keys_hash() != committed {
        return Err("those words are not the spare of that key. Nothing was made".into());
    }
    let next = SpareKey::generate(&OsEntropy);
    // The rule stays unless something else was said. Only the spare can move it.
    let rule = said.unwrap_or_else(|| old_rule.clone());
    not_own_witness(rule.as_ref(), &[old_keys, committed, next.keys_hash()])?;
    let change = KeyChange::sign_ruled(
        &spare,
        old_keys,
        next.keys_hash(),
        &apps,
        (
            old_rule.as_ref().map(Rule::hash),
            rule.as_ref().map(Rule::hash),
        ),
        &OsEntropy,
    )
    .map_err(e)?;
    changes.push(change.clone());
    let key = ReleaseKey::from_spare(&spare, next.keys_hash(), changes).with_rule(rule);
    let statement = PathBuf::from(format!("{}.kibkey", out.display()));
    write_key(&out, &key, &passphrase)?;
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
    match key.rule() {
        Some(rule) => say_rule(rule),
        None if old_rule.is_some() => println!("No witness has to approve releases any more."),
        None => {}
    }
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

fn write_private(path: &Path, text: &str) -> Result<(), String> {
    let mut f = kibiina_sync::private::create_new(path).map_err(|e| {
        format!(
            "could not make {} (it must not exist yet): {e}",
            path.display()
        )
    })?;
    keep(&mut f, text)
}

/// Write it and wait for the drive: a new key that a power cut leaves empty is
/// found out only when it is needed.
fn keep(f: &mut std::fs::File, text: &str) -> Result<(), String> {
    use std::io::Write;
    f.write_all(text.as_bytes())
        .and_then(|()| f.sync_all())
        .map_err(|e| e.to_string())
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
        "key" => match arg(1, "new, show, witness-id, check, change or lock")?.as_str() {
            "new" => {
                let path = PathBuf::from(arg(2, "a file to keep the key in")?);
                must_not_exist(&path)?;
                let rule = witness_flags(a)?.flatten();
                let passphrase = new_passphrase()?;
                let (key, spare) = ReleaseKey::generate(&OsEntropy);
                not_own_witness(rule.as_ref(), &[key.identity().keys_hash(), *key.spare()])?;
                let key = key.with_rule(rule);
                write_key(&path, &key, &passphrase)?;
                println!("Made the publisher key in {}.", path.display());
                println!(
                    "Its fingerprint: {}",
                    show_fingerprint(&key.identity().fingerprint())
                );
                if let Some(rule) = key.rule() {
                    say_rule(rule);
                }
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
                println!(
                    "If you forget the passphrase, the words and any release you packed make a new key. Keep the passphrase apart from the key file and from the words."
                );
                Ok(())
            }
            "check" => {
                let key = read_key(Path::new(&arg(2, "the key file")?))?;
                if read_spare(a.show)?.keys_hash() != *key.spare() {
                    return Err(
                        "these words are NOT the spare of that key. Check the paper word by word"
                            .into(),
                    );
                }
                println!("These words are the spare of that key.");
                Ok(())
            }
            "change" => change_key(a, &arg(2, "the old key file or a release it signed")?),
            "lock" => lock_key(a, Path::new(&arg(2, "the key file")?)),
            "show" => {
                let key = read_key(Path::new(&arg(2, "the key file")?))?;
                println!("{}", show_fingerprint(&key.identity().fingerprint()));
                Ok(())
            }
            "witness-id" => {
                let key = read_key(Path::new(&arg(2, "the key file")?))?;
                println!("{}", hex::encode(&key.identity().keys_hash()));
                Ok(())
            }
            _ => Err("app key new, show, witness-id, check, change or lock, then <file>".into()),
        },
        "approve" => approve(a, &arg(1, "the app file")?),
        "pack" => {
            let folder = arg(1, "the folder with the app")?;
            let key_path = Path::new(need_opt(a, "--key", "key file")?);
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
            let key = read_key(key_path)?;
            let entry = opt(a, "--entry").unwrap_or("index.html");
            // A sealed app is a script; the shell itself says when it has
            // started (ADR-0068).
            let promises = entry.ends_with(".js")
                || files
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
                .open_unapproved()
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
            if let Some(rule) = key.rule() {
                println!(
                    "No phone will run it yet: it needs {} of {} witnesses. Send {} and the release id to a witness, the id by another road.",
                    rule.need(),
                    rule.witnesses().len(),
                    out.display()
                );
            }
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
            // Our own builds prove themselves another way (ADR-0057).
            if !promises && !kibiina_engine::update::is_own_release(app) {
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
            let now = inst.current().map_err(|x| x.to_string())?;
            if now.is_some_and(|i| i.opened.manifest.sealed()) {
                return Err("this app is sealed: it runs inside the Kibiina app, not in a browser. Open it from Kibiina".into());
            }
            let apps = home.join("apps");
            let asked: Option<u16> = opt(a, "--port")
                .map(|p| p.parse().map_err(|_| "--port is a number"))
                .transpose()?;
            let port = choose_port(&apps, inst.app(), asked).map_err(|x| x.to_string())?;
            let before = remembered_port(&apps, inst.app());
            let hosts: Vec<String> = a
                .app_opts
                .iter()
                .filter(|(k, _)| k == "--public-host")
                .map(|(_, v)| v.to_ascii_lowercase())
                .collect();
            let srv = if hosts.is_empty() {
                Server::start(apps.clone(), inst.app(), port)
            } else {
                Server::start_public(apps.clone(), inst.app(), port, &hosts)
            }
            .map_err(|x| {
                format!("could not listen on port {port}: {x}. It may be running already")
            })?;
            let port = srv.addr().port();
            if let Some(old) = before.filter(|old| *old != port) {
                println!(
                    "Note: this app was on port {old}. The browser takes port {port} for a different site, so what the app saved there stays there."
                );
            }
            remember_port(&apps, inst.app(), port).map_err(|x| x.to_string())?;
            if hosts.is_empty() {
                println!(
                    "Open http://localhost:{port} in the browser on this device. Only this device can reach it. Press Ctrl-C to stop."
                );
            } else {
                println!(
                    "Public site for {} on port {port}. Point a forwarder on this device at that port. Anyone who reaches the name can read every file in the release. Press Ctrl-C to stop.",
                    hosts.join(" and ")
                );
            }
            srv.wait();
            Ok(())
        }
        "" => {
            println!("kibiina app key new <file> | key show <file> | key check <file> [--show]");
            println!(
                "kibiina app key witness-id <file>       (to name a witness: key new or change --witness ID [--need N])"
            );
            println!(
                "kibiina app approve <file> --key <witness key> --out <file> [--same-as <folder>]"
            );
            println!(
                "kibiina app key change <old key file or release> --last-good APP=N --out <new key file> [--show]"
            );
            println!("kibiina app key lock <file> --out <new key file>   (new passphrase)");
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
            println!(
                "kibiina app serve --app NAME --public-host example.com   (a website, behind a forwarder)"
            );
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
