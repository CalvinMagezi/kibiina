//! The keeper road: a hub that serves sealed files to other devices (the app
//! calls it the keeper), this device's link to one, and the stores a sync
//! uses. Shared by the command and the engine. See `docs/HUB.md`.
//!
//! The messages here are for people at a terminal. The engine never sends
//! them: it sends codes.

use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use kibiina_net::client::Stats;
use kibiina_net::{AddressBook, HttpStore, HubUrl, Level, Link, PqCache, Retry, Roster, Search};
use kibiina_node::Profile;
use kibiina_node::recover::RestoreReport;
use kibiina_sync::{BlindStore, DirBlindStore};

pub mod secret;
mod serve;
pub mod usage;

pub use serve::{HubOpts, Started, hub_number, line, start, store_dir};

pub const DEFAULT_LISTEN: &str = "127.0.0.1:8787";
pub const LAN_LISTEN: &str = "0.0.0.0:8787";
/// Where the hub has answered before (ADR-0052). On this device only.
pub(crate) const SEEN: &str = "hub.seen";
/// What is known of the hub's post-quantum key (ADR-0056). On this device only.
pub(crate) const PQ: &str = "hub.pq";

/// Why something with the hub did not work.
#[derive(Debug)]
pub enum Fault {
    /// Said for a person.
    Said(String),
    /// From the circle itself.
    Node(kibiina_core::Error),
}

impl From<String> for Fault {
    fn from(m: String) -> Self {
        Self::Said(m)
    }
}

impl From<&str> for Fault {
    fn from(m: &str) -> Self {
        Self::Said(m.to_string())
    }
}

impl From<kibiina_core::Error> for Fault {
    fn from(e: kibiina_core::Error) -> Self {
        Self::Node(e)
    }
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Said(m) => f.write_str(m),
            Self::Node(e) => e.fmt(f),
        }
    }
}

/// A secret kept in a file only its owner can read.
pub(crate) fn write_secret(path: &Path, text: &str) -> Result<(), String> {
    use std::fs::OpenOptions;
    let mut o = OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o
        .open(path)
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        // A file that already existed keeps its old mode; set it again.
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub(crate) fn read_secret(path: &Path) -> Option<String> {
    let t = std::fs::read_to_string(path).ok()?;
    let t = t.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// Ask a hub how it is, for `link` to say. Uses the road's own client.
pub fn check(r: &Road) -> Result<String, String> {
    // The listing of nothing is the cheapest call every hub answers.
    r.store
        .list("0000000000000000/")
        .map_err(|e| e.to_string())?;
    Ok(if r.name.contains("khub://") {
        "Reached the hub over the secure road. Only devices on its list can do this.".to_string()
    } else {
        "Reached the hub. It answered with the key you gave.".to_string()
    })
}

/// Point this device at a hub. The address may carry the secret
/// (`khub://KEY:SECRET@host:port`, or `http://TOKEN@host:port` for the old
/// road); it is moved to a private file and the address is kept without it.
pub fn link(p: &mut Profile, home: &Path, address: &str) -> Result<HubUrl, Fault> {
    let url = HubUrl::parse(address)?;
    let address = url.without_token();
    if let Some(t) = &url.token {
        std::fs::create_dir_all(home).map_err(|e| e.to_string())?;
        let same_hub = p.hub() == Some(address.as_str());
        secret::pasted(p, home, t, same_hub)?;
        // A new line is the newest word on where the hub is.
        if !same_hub {
            AddressBook::forget(&home.join(SEEN));
        }
    } else if secret::newest(home).is_none() {
        return Err("that address has no secret in it. Use the whole line the hub printed".into());
    }
    p.set_hub(&address)?;
    Ok(url)
}

/// The road to a hub. On the secure road `device_secret` is this device's key,
/// or on a restore the recovery member's.
pub fn hub_road(addr: &str, home: &Path, device_secret: &[u8; 32]) -> Result<Road, String> {
    let c = client(addr, home, device_secret, Retry::default())?
        // A person on a slow link must not face a blank screen (G-283).
        .with_notice(Arc::new(|m| eprintln!("kibiina: {m}")));
    usage::track(c.stats());
    Ok(Road {
        name: format!("the hub at {addr}"),
        stats: Some(c.stats()),
        secret: HubUrl::parse(addr)
            .ok()
            .and_then(|u| u.hub_public)
            .and_then(|k| secret::link_for(home, *device_secret, k).ok())
            .map(|l| l.psk),
        store: Box::new(c),
    })
}

/// One short question to the hub, for `doctor --hub` (G-305): does it answer and
/// let this device in? One try, so it ends soon when it does not.
pub fn ask(addr: &str, home: &Path, device_secret: &[u8; 32]) -> Result<(), String> {
    let retry = Retry {
        attempts: 1,
        connect_timeout: std::time::Duration::from_secs(10),
        io_timeout: std::time::Duration::from_secs(10),
        ..Retry::default()
    };
    let c = client(addr, home, device_secret, retry)?;
    // The listing of nothing is the cheapest call every hub answers.
    c.list("0000000000000000/")
        .map(drop)
        .map_err(|e| e.to_string())
}

/// The secure road, with what this device knows about where the hub is, and
/// the means to find it again (ADR-0052).
pub(crate) fn secure_client(url: HubUrl, link: Link, home: &Path, retry: Retry) -> HttpStore {
    let book = AddressBook::new(home.join(SEEN), link.hub_public);
    let pq = PqCache::open(home.join(PQ), link.hub_public);
    HttpStore::secure_with_retry(url, link, retry)
        .with_pq_cache(pq)
        .with_book(book)
        .with_search(Search::default())
}

fn client(
    addr: &str,
    home: &Path,
    device_secret: &[u8; 32],
    retry: Retry,
) -> Result<HttpStore, String> {
    let url = HubUrl::parse(addr)?;
    let c = match url.hub_public {
        Some(hub_public) => {
            let link = secret::link_for(home, *device_secret, hub_public)?;
            secure_client(url, link, home, retry)
        }
        None => {
            let token = secret::newest(home)
                .ok_or("this device has a hub but no secret for it. Run `kibiina link` again with the whole line the hub printed")?;
            HttpStore::with_retry(url, &token, retry)
        }
    };
    Ok(c)
}

/// Restore a blank device from the words. A hub on the secure road does not
/// know a blank device, so the road is opened with the recovery member's key,
/// which the circle's roster always lists.
pub fn restore(
    p: &mut Profile,
    home: &Path,
    words: &str,
) -> Result<(RestoreReport, Option<String>), Fault> {
    let secure_hub = p
        .hub()
        .is_some_and(|a| HubUrl::parse(a).is_ok_and(|u| u.hub_public.is_some()));
    if secure_hub {
        let addr = p.hub().unwrap_or_default().to_string();
        let mut failed = None;
        let mut recovery = None;
        let r = p.restore_with(words, |secret| {
            recovery = Some(*secret);
            match hub_road(&addr, home, secret) {
                Ok(r) => r.store,
                Err(m) => {
                    failed = Some(m);
                    Box::new(kibiina_sync::MemBlindStore::new())
                }
            }
        });
        if let Some(m) = failed {
            return Err(m.into());
        }
        let report = r?;
        // The hub knows the recovery member and no one else yet. This device
        // has a new key of its own, so the recovery member, which the hub lists
        // as an admin, tells the hub about it now (G-288). Without this the
        // restored device is refused by the hub until another admin device has
        // synced, and with every other device lost that is never.
        let note = recovery.and_then(|s| send_roster(p, home, &s, true));
        // The records hold the newest secret the circle has drawn.
        secret::follow(p, home);
        return Ok((report, note));
    }
    let roads = roads(p, home).map_err(|_| {
        "restore needs --folder <the shared folder> or --hub <the hub's line>".to_string()
    })?;
    let report = p.restore(words, roads[0].store.as_ref())?;
    Ok((report, None))
}

/// A hub that is a member sets its roster from its own copy of the circle.
pub fn follow_circle(p: &Profile, roster: &Roster) {
    let Ok(r) = p.hub_roster() else { return };
    let devices: Vec<_> = r
        .devices
        .iter()
        .map(|(k, a)| (*k, if *a { Level::Admin } else { Level::Member }))
        .collect();
    // A roster of a lower version than the hub holds is an old view of the
    // circle (an admin sent a newer one). Keep the newer one.
    let _ = roster.replace(None, r.version, devices);
}

/// An admin device tells the hub who the circle has, when that changed since
/// it last did. This is how removing a device from the circle cuts it off the
/// hub (ADR-0023). Says nothing when there is nothing to say.
pub fn push_roster(p: &Profile, home: &Path) -> Option<String> {
    let me = p.channel_public();
    let r = p.hub_roster().ok()?;
    if !r.devices.iter().any(|(k, admin)| *admin && *k == me) {
        return None;
    }
    send_roster(p, home, &p.channel_secret(), false)
}

/// Send the hub the roster this device's copy of the circle gives, speaking as
/// the device whose channel key is `secret`: this device's own, or on a restore
/// the recovery member's. `restoring` only changes the words of the notice.
fn send_roster(p: &Profile, home: &Path, secret: &[u8; 32], restoring: bool) -> Option<String> {
    let addr = p.hub()?;
    let url = HubUrl::parse(addr).ok()?;
    let hub_public = url.hub_public?;
    let r = p.hub_roster().ok()?;
    let mark = home.join("hub-roster.sent");
    let devices: Vec<_> = r
        .devices
        .iter()
        .map(|(k, a)| (*k, if *a { Level::Admin } else { Level::Member }))
        .collect();
    // The mark holds the list as well as its version: a newer command can give
    // a different list for the same circle, and the hub must hear it (G-298).
    let tag = format!(
        "{} {} {}",
        kibiina_core::hex::encode(&hub_public),
        r.version,
        kibiina_core::hex::encode(&kibiina_crypto::mac::sha256(
            kibiina_net::roster::render_devices(&devices).as_bytes()
        ))
    );
    if read_secret(&mark).as_deref() == Some(tag.as_str()) {
        return None;
    }
    let link = secret::link_for(home, *secret, hub_public).ok()?;
    let client = secure_client(url, link, home, Retry::default());
    usage::track(client.stats());
    match client.send_roster(r.version, &devices) {
        Ok(true) => {
            let _ = write_secret(&mark, &tag);
            Some(format!(
                "The hub now knows which {} devices the circle has.",
                devices.len()
            ))
        }
        Ok(false) => {
            // The hub holds this version or a newer one. That is fine for a
            // device that is already on its list. A restoring device may not
            // be, so say what to do rather than let its next sync fail.
            let _ = write_secret(&mark, &tag);
            (restoring && !hub_lists(p, home)).then(not_listed_note)
        }
        Err(e) if restoring => Some(format!(
            "The records are back, but the hub would not take this device onto its list ({e}). {}",
            not_listed_note()
        )),
        Err(e) => Some(format!(
            "Could not tell the hub which devices the circle has ({e}). Run `kibiina sync` again, or a device you just added cannot use the hub yet."
        )),
    }
}

/// Can this device get through the hub's door with its own key? A cheap list.
fn hub_lists(p: &Profile, home: &Path) -> bool {
    match hub_road(p.hub().unwrap_or_default(), home, &p.channel_secret()) {
        Ok(road) => road.store.list("").is_ok(),
        Err(_) => false,
    }
}

fn not_listed_note() -> String {
    "This device is not on the hub's list yet, so `kibiina sync` will be refused. \
     A device of the circle that is an admin runs `kibiina sync` once and the hub learns it. \
     If every other device is lost, stop the hub, move its `hub.roster` file aside, start it again \
     with `--expect` and the number `kibiina status` shows here, then run `kibiina sync` here."
        .into()
}

/// One way to reach the circle's files.
pub struct Road {
    pub name: String,
    pub store: Box<dyn BlindStore>,
    /// Bytes used, for a hub.
    pub stats: Option<Arc<Stats>>,
    /// The newest link secret this road was opened with, on the secure road.
    pub secret: Option<[u8; 32]>,
}

impl Road {
    /// Call after using the road: once the hub has answered to the newest
    /// secret, the earlier ones are dropped.
    pub fn settle(&self, home: &Path) {
        if let (Some(s), Some(stats)) = (&self.secret, &self.stats)
            && stats.answered_newest()
        {
            secret::answered(home, s);
        }
    }
}

/// The stores this device syncs with: its hub when it has one, and its shared
/// folder when it has one. Both is fine, and gives the circle two copies.
pub fn roads(p: &Profile, home: &Path) -> Result<Vec<Road>, String> {
    let mut out = Vec::new();
    if let Some(addr) = p.hub() {
        out.push(hub_road(addr, home, &p.channel_secret())?);
    }
    if let Some(f) = p.folder() {
        out.push(Road {
            name: format!("the folder {}", f.display()),
            store: Box::new(DirBlindStore::new(f.to_path_buf())),
            stats: None,
            secret: None,
        });
    }
    if out.is_empty() {
        return Err("no shared folder is set on this device yet. Say where it is: kibiina sync --folder <the shared folder>, or link a hub: kibiina link <the line the hub printed>".into());
    }
    Ok(out)
}
