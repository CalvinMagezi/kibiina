//! `kibiina app`: host an app in a circle (docs/APP_DELIVERY.md). A thin layer
//! over `kibiina_node::app`. Most verbs need no circle: a release can be made
//! on one machine, carried by any road and installed on another.

use std::path::{Path, PathBuf};

use kibiina_core::hex;
use kibiina_crypto::OsEntropy;
use kibiina_node::Profile;
use kibiina_node::app::serve::{Server, choose_port, remember_port, remembered_port};
use kibiina_node::app::{
    Carried, Installer, Outcome, PackInput, Refusal, ReleaseKey, UpdateReport, find_secrets, pack,
    parse_fingerprint, promises_to_confirm, read_folder, show_fingerprint,
};

use super::{Args, friendly, hub};

const KEY_MAGIC: &str = "kibiina-app-key/1";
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
    !matches!(verb(a), "put" | "update")
}

fn read_key(path: &Path) -> Result<ReleaseKey, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("could not read the key file {}: {e}", path.display()))?;
    let mut lines = text.lines();
    if lines.next() != Some(KEY_MAGIC) {
        return Err("that file is not a kibiina app key".into());
    }
    let seed = hex::decode_array::<32>(lines.next().unwrap_or("").trim())
        .map_err(|_| "the key file is damaged".to_string())?;
    Ok(ReleaseKey::from_seed(seed))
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
        "key" => match arg(1, "new or show")?.as_str() {
            "new" => {
                let path = PathBuf::from(arg(2, "a file to keep the key in")?);
                let key = ReleaseKey::generate(&OsEntropy);
                write_private(
                    &path,
                    &format!("{KEY_MAGIC}\n{}\n", hex::encode(key.seed())),
                )?;
                println!("Made the publisher key in {}.", path.display());
                println!(
                    "Its fingerprint: {}",
                    show_fingerprint(&key.identity().fingerprint())
                );
                println!(
                    "Keep the file offline and keep a second copy somewhere else. Whoever holds it can put code on every phone that trusts this fingerprint, and if it is lost the phones must be told a new one (G-231)."
                );
                println!(
                    "Give the fingerprint to each person who installs, by a road that is not the release itself."
                );
                Ok(())
            }
            "show" => {
                let key = read_key(Path::new(&arg(2, "the key file")?))?;
                println!("{}", show_fingerprint(&key.identity().fingerprint()));
                Ok(())
            }
            _ => Err("app key new <file>, or app key show <file>".into()),
        },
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
            if !promises {
                println!(
                    "Note: {entry} does not say when it has started, so a phone cannot put a broken version of it aside by itself. If an earlier release did say so, phones will put this one aside. See docs/APP_DELIVERY.md, \"Writing an app for this\"."
                );
            }
            Ok(())
        }
        "install" => {
            let bytes = std::fs::read(arg(1, "the app file")?).map_err(|x| x.to_string())?;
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
                        show_fingerprint(&i.opened.identity.fingerprint())
                    ),
                    Ok(None) => println!("{name}: nothing installed yet."),
                    Err(x) => println!("{name}: PROBLEM: {x}"),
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
            println!("kibiina app key new <file> | key show <file>");
            println!(
                "kibiina app pack <folder> --app NAME --version N --key FILE --out FILE [--entry index.html] [--prev ID] [--allow-secret PATH]"
            );
            println!(
                "kibiina app put <file>                  (in a circle: send it to every device)"
            );
            println!("kibiina app install <file> [--pin FP]    (from a file, any road)");
            println!("kibiina app update --app NAME [--pin FP] (from the circle)");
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
        "update" => {
            let inst = installer(home, a)?;
            let mut roads = hub::roads(p, home).unwrap_or_default();
            // The folder first: it costs no data. Then the hub for the rest.
            roads.sort_by_key(|r| r.stats.is_some());
            let pin = pin_arg(a)?;
            let mut roads = roads.iter().peekable();
            let r = loop {
                let road = roads.next();
                let result = p.app_update(&inst, road.map(|r| r.store.as_ref()), pin);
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
            match r.outcome {
                Outcome::UpToDate => println!("Up to date."),
                Outcome::Updated { from, to } => println!(
                    "{} is now at version {to}{}. {} bytes fetched, {} bytes already here.",
                    inst.app(),
                    from.map_or(String::new(), |f| format!(" (was {f})")),
                    r.fetched_bytes,
                    r.reused_bytes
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
