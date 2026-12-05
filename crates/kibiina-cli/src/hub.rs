//! The hub road: `kibiina hub` serves a folder of sealed files to other
//! devices, `kibiina link` points this device at a hub, and `roads` gives the
//! stores a sync should use. See `docs/HUB.md`.

use std::io::Write;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kibiina_core::crypto::Entropy;
use kibiina_net::client::Stats;
use kibiina_net::{HttpStore, Hub, HubConfig, HubUrl};
use kibiina_node::Profile;
use kibiina_sync::{BlindStore, DirBlindStore};

pub const DEFAULT_LISTEN: &str = "127.0.0.1:8787";
pub const LAN_LISTEN: &str = "0.0.0.0:8787";

/// What the person asked of `kibiina hub`.
#[derive(Default)]
pub struct HubOpts {
    pub dir: Option<PathBuf>,
    pub listen: Option<String>,
    pub lan: bool,
    pub max_bytes: Option<u64>,
    pub allow_bearer: bool,
    pub allow_hosts: Vec<String>,
}

/// A secret kept in a file only its owner can read.
fn write_secret(path: &Path, text: &str) -> Result<(), String> {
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

fn read_secret(path: &Path) -> Option<String> {
    let t = std::fs::read_to_string(path).ok()?;
    let t = t.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// The token this device's own hub asks for. Made once, 192 bits, kept in the
/// home folder. `KIBIINA_HUB_TOKEN` overrides it, so a service manager can
/// supply it without a file.
fn hub_token(home: &Path) -> Result<String, String> {
    if let Ok(t) = std::env::var("KIBIINA_HUB_TOKEN")
        && !t.is_empty()
    {
        return Ok(t);
    }
    let path = home.join("hub.token");
    if let Some(t) = read_secret(&path) {
        return Ok(t);
    }
    std::fs::create_dir_all(home).map_err(|e| e.to_string())?;
    let mut raw = [0u8; 24];
    kibiina_crypto::OsEntropy.fill(&mut raw);
    let token = kibiina_core::hex::encode(&raw);
    write_secret(&path, &token)?;
    Ok(token)
}

/// The token this device uses to talk to a hub it is linked to.
fn link_token(home: &Path) -> Option<String> {
    std::env::var("KIBIINA_HUB_TOKEN")
        .ok()
        .filter(|t| !t.is_empty())
        .or_else(|| read_secret(&home.join("hub-link.token")))
}

/// The address other devices on this network can reach us at, found without
/// sending anything: a UDP socket "connected" to a far address only asks the
/// system which interface it would use.
fn lan_ip() -> Option<IpAddr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

/// Where a hub keeps its files.
pub fn store_dir(home: &Path, o: &HubOpts) -> PathBuf {
    o.dir.clone().unwrap_or_else(|| home.join("hub-store"))
}

/// Ask a hub how it is, for `link` to say. Uses the road's own client.
pub fn check(r: &Road) -> Result<String, String> {
    // The listing of nothing is the cheapest call every hub answers.
    r.store
        .list("0000000000000000/")
        .map_err(|e| e.to_string())?;
    Ok("Reached the hub. It answered with the key you gave.".to_string())
}

pub fn human_bytes(n: u64) -> String {
    match n {
        0..=999 => format!("{n} bytes"),
        1_000..=999_999 => format!("{:.1} KB", n as f64 / 1e3),
        _ => format!("{:.1} MB", n as f64 / 1e6),
    }
}

/// Start the hub and keep it going. `tick` runs every `every` seconds on this
/// thread (the member's own sync against the same folder), and the hub itself
/// serves on its own threads.
pub fn serve(
    home: &Path,
    o: &HubOpts,
    every: Option<u64>,
    mut tick: impl FnMut(),
) -> Result<(), String> {
    let token = hub_token(home)?;
    let dir = store_dir(home, o);
    let listen = o
        .listen
        .as_deref()
        .unwrap_or(if o.lan { LAN_LISTEN } else { DEFAULT_LISTEN });
    let addr: SocketAddr = listen
        .parse()
        .map_err(|_| format!("--listen needs an address like 127.0.0.1:8787, not {listen:?}"))?;
    let mut cfg = HubConfig::new(&dir, &token);
    if let Some(m) = o.max_bytes {
        cfg.max_bytes = m;
    }
    cfg.allow_bearer = o.allow_bearer;
    cfg.allowed_hosts = o.allow_hosts.clone();
    let hub = Hub::bind(addr, cfg).map_err(|e| match e.kind() {
        std::io::ErrorKind::AddrInUse => format!(
            "{listen} is already in use. Is a hub already running? Choose another with --listen"
        ),
        _ => format!("cannot start the hub on {listen}: {e}"),
    })?;
    let bound = hub.local_addr();
    let handle = hub.spawn();
    println!(
        "The hub is running. It keeps sealed files in {} and cannot read them.",
        dir.display()
    );
    println!("Listening on {bound}.");
    let shown = if bound.ip().is_loopback() {
        println!(
            "Only this device can reach it. To let your other devices in, stop it and run `kibiina hub --lan`."
        );
        bound
    } else {
        match lan_ip() {
            Some(ip) => SocketAddr::new(ip, bound.port()),
            None => bound,
        }
    };
    let u = HubUrl {
        host: shown.ip().to_string(),
        port: shown.port(),
        token: None,
    };
    println!("On each other device, run:");
    println!("  kibiina link {}", u.with_token(&token));
    println!("That line holds the key to this hub. Send it only to people you trust.");
    println!(
        "Files on the hub are sealed, so the key lets someone store and fetch them, never read them."
    );
    if !bound.ip().is_loopback() {
        println!(
            "This road is not encrypted. Use it on your own Wi-Fi, or through a VPN or tunnel."
        );
    }
    let _ = std::io::stdout().flush();
    match every {
        Some(secs) => loop {
            tick();
            std::thread::sleep(std::time::Duration::from_secs(secs));
        },
        None => loop {
            std::thread::park();
            let _ = &handle;
        },
    }
}

/// Point this device at a hub. The address may carry the token (`http://TOKEN@host:port`);
/// it is moved to a private file and the address is kept without it.
pub fn link(p: &mut Profile, home: &Path, address: &str) -> Result<HubUrl, String> {
    let url = HubUrl::parse(address)?;
    if let Some(t) = &url.token {
        std::fs::create_dir_all(home).map_err(|e| e.to_string())?;
        write_secret(&home.join("hub-link.token"), t)?;
    } else if link_token(home).is_none() {
        return Err("that address has no key in it. Use the whole line the hub printed: http://KEY@host:port".into());
    }
    p.set_hub(&url.without_token()).map_err(|e| e.to_string())?;
    Ok(url)
}

/// One way to reach the circle's files.
pub struct Road {
    pub name: String,
    pub store: Box<dyn BlindStore>,
    /// Bytes used, for a hub.
    pub stats: Option<Arc<Stats>>,
}

/// The stores this device syncs with: its hub when it has one, and its shared
/// folder when it has one. Both is fine, and gives the circle two copies.
pub fn roads(p: &Profile, home: &Path) -> Result<Vec<Road>, String> {
    let mut out = Vec::new();
    if let Some(addr) = p.hub() {
        let url = HubUrl::parse(addr)?;
        let token = link_token(home)
            .ok_or("this device has a hub but no key for it. Run `kibiina link` again with the whole line the hub printed")?;
        let c = HttpStore::new(url, &token);
        out.push(Road {
            name: format!("the hub at {addr}"),
            stats: Some(c.stats()),
            store: Box::new(c),
        });
    }
    if let Some(f) = p.folder() {
        out.push(Road {
            name: format!("the folder {}", f.display()),
            store: Box::new(DirBlindStore::new(f.to_path_buf())),
            stats: None,
        });
    }
    if out.is_empty() {
        return Err("no shared folder is set on this device yet. Say where it is: kibiina sync --folder <the shared folder>, or link a hub: kibiina link <the line the hub printed>".into());
    }
    Ok(out)
}
