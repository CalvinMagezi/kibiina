//! The hub road: `kibiina hub` serves a folder of sealed files to other
//! devices, `kibiina link` points this device at a hub, and `roads` gives the
//! stores a sync should use. See `docs/HUB.md`.

use std::io::Write;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kibiina_core::crypto::Entropy;
use kibiina_net::client::{Stats, StatsSnapshot};
use kibiina_net::{
    AddressBook, Discover, HttpStore, Hub, HubConfig, HubUrl, Level, Link, Retry, Roster, Search,
    Secrets, SecureConfig, Shares,
};

use crate::hub_secret;
use kibiina_node::Profile;
use kibiina_sync::{BlindStore, DirBlindStore};

pub const DEFAULT_LISTEN: &str = "127.0.0.1:8787";
pub const LAN_LISTEN: &str = "0.0.0.0:8787";
/// Where the hub has answered before (ADR-0052). On this device only.
const SEEN: &str = "hub.seen";

/// What the person asked of `kibiina hub`.
#[derive(Default, Clone)]
pub struct HubOpts {
    pub dir: Option<PathBuf>,
    pub listen: Option<String>,
    pub lan: bool,
    pub max_bytes: Option<u64>,
    /// The end of `max_bytes` kept for records (ADR-0045).
    pub records_room: Option<u64>,
    /// What each member device may store in 30 days. 0 is no limit.
    pub share_pictures: Option<u64>,
    pub share_records: Option<u64>,
    /// Numbers (`hub_number`) of devices with no share.
    pub no_share: Vec<String>,
    pub allow_bearer: bool,
    pub allow_hosts: Vec<String>,
    /// Also serve the old shared-token road, which is not encrypted. Always on
    /// when the hub listens on this device only.
    pub plain: bool,
    /// The hub key (64 hex digits, printed by `kibiina link`) of the device that owns this hub. With
    /// none, the first device to link becomes the owner.
    pub owner: Option<String>,
    /// The start of the number (`hub_number`) of the only device that may claim
    /// a hub with no owner yet. Short enough to type from one screen to another.
    pub expect: Option<String>,
    /// Throw away the secrets in the link line and draw a new one, for a line
    /// that leaked (ADR-0043).
    pub new_secret: bool,
    /// Other ways to reach this hub, to put in the link line: a name, a VPN
    /// address, a second network (ADR-0052).
    pub addresses: Vec<String>,
    /// Do not answer devices that look for this hub on the network.
    pub hidden: bool,
}

/// The fewest hex digits `--expect` takes.
const EXPECT_DIGITS: usize = kibiina_net::MIN_EXPECT * 2;

/// The number a person reads off one screen and types on the hub: the first 16
/// hex digits of the device's channel key, in fours.
pub fn hub_number(channel_public: &[u8; 32]) -> String {
    let h = kibiina_core::hex::encode(&channel_public[..kibiina_net::MIN_EXPECT]);
    h.as_bytes()
        .chunks(4)
        .map(String::from_utf8_lossy)
        .collect::<Vec<_>>()
        .join("-")
}

/// The shares the person asked for, over the usual ones.
fn shares(home: &Path, o: &HubOpts) -> Result<Shares, String> {
    let usual = Shares::default();
    Ok(Shares {
        pictures: o.share_pictures.unwrap_or(usual.pictures),
        records: o.share_records.unwrap_or(usual.records),
        exempt: o
            .no_share
            .iter()
            .map(|n| parse_number("--no-share", n))
            .collect::<Result<_, _>>()?,
        file: Some(home.join("hub.shares")),
    })
}

/// What the hub will let a member device store, in one line.
fn shares_line(s: &Shares) -> String {
    let mb = |n: u64| match n {
        0 => "any amount".to_string(),
        n => format!("up to {}", human_bytes(n)),
    };
    if s.pictures == 0 && s.records == 0 {
        "No device has a share: any device on the list can fill this hub.".into()
    } else {
        format!(
            "Each device that is not an admin may store {} of pictures and kept files, and {} of records, in any 30 days.",
            mb(s.pictures),
            mb(s.records)
        )
    }
}

/// The bytes of a number as typed: hex, with any dashes, colons or spaces.
fn parse_number(flag: &str, text: &str) -> Result<Vec<u8>, String> {
    let digits: String = text
        .chars()
        .filter(|c| !matches!(c, '-' | ':' | ' '))
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let bad = || {
        format!(
            "{flag} needs the number `kibiina status` shows on that device: at least {EXPECT_DIGITS} of the digits 0-9 and a-f"
        )
    };
    if digits.len() < EXPECT_DIGITS
        || digits.len() > 64
        || digits.len() % 2 != 0
        || !digits.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(bad());
    }
    (0..digits.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&digits[i..i + 2], 16).map_err(|_| bad()))
        .collect()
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

/// The hub's own key for the secure road and the secret in the link line.
/// Made once, kept in a file only its owner can read.
fn hub_channel(home: &Path) -> Result<([u8; 32], [u8; 32]), String> {
    let path = home.join("hub.channel");
    if let Some(t) = read_secret(&path) {
        let (a, b) = t.split_once(' ').ok_or("hub.channel is damaged")?;
        let dec = |h: &str| {
            kibiina_core::hex::decode_array::<32>(h).map_err(|_| "hub.channel is damaged")
        };
        return Ok((dec(a)?, dec(b)?));
    }
    std::fs::create_dir_all(home).map_err(|e| e.to_string())?;
    let (mut secret, mut psk) = ([0u8; 32], [0u8; 32]);
    kibiina_crypto::OsEntropy.fill(&mut secret);
    kibiina_crypto::OsEntropy.fill(&mut psk);
    write_secret(
        &path,
        &format!(
            "{} {}\n",
            kibiina_core::hex::encode(&secret),
            kibiina_core::hex::encode(&psk)
        ),
    )?;
    Ok((secret, psk))
}

/// The hub's key that a new link secret is sealed to (ADR-0043). Made once.
fn hub_box(home: &Path) -> Result<[u8; 32], String> {
    let path = home.join("hub.box");
    if let Some(t) = read_secret(&path) {
        return kibiina_core::hex::decode_array::<32>(&t).map_err(|_| "hub.box is damaged".into());
    }
    let mut key = [0u8; 32];
    kibiina_crypto::OsEntropy.fill(&mut key);
    write_secret(&path, &kibiina_core::hex::encode(&key))?;
    Ok(key)
}

/// Throw every old secret away and draw a new one. `hub.channel` keeps the hub's
/// key, so only the secret in the line changes.
fn forget_secrets(home: &Path, hub_secret: &[u8; 32], secrets: &Secrets) -> Result<(), String> {
    let mut psk = [0u8; 32];
    kibiina_crypto::OsEntropy.fill(&mut psk);
    write_secret(
        &home.join("hub.channel"),
        &format!(
            "{} {}\n",
            kibiina_core::hex::encode(hub_secret),
            kibiina_core::hex::encode(&psk)
        ),
    )?;
    secrets.reset(psk).map_err(|e| e.to_string())
}

/// The `--address` values as the link line lists them. With no port, the hub's
/// own.
fn extra_addresses(given: &[String], port: u16) -> Result<Vec<(String, u16)>, String> {
    given
        .iter()
        .map(|a| {
            let bad = || format!("--address needs a name or address, maybe with :port, not {a:?}");
            let v6_bare = a.parse::<std::net::Ipv6Addr>().is_ok();
            let has_port = !v6_bare
                && a.rsplit_once(':')
                    .is_some_and(|(h, _)| !a.starts_with('[') || h.ends_with(']'));
            let text = match (v6_bare, has_port) {
                (true, _) => format!("http://[{a}]:{port}"),
                (false, true) => format!("http://{a}"),
                (false, false) => format!("http://{a}:{port}"),
            };
            let u = HubUrl::parse(&text).map_err(|_| bad())?;
            if u.token.is_some() || !u.others.is_empty() {
                return Err(bad());
            }
            Ok((u.host, u.port))
        })
        .collect()
}

fn cfg_plain(o: &HubOpts, bound: &SocketAddr) -> bool {
    o.plain || bound.ip().is_loopback()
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
    Ok(if r.name.contains("khub://") {
        "Reached the hub over the secure road. Only devices on its list can do this.".to_string()
    } else {
        "Reached the hub. It answered with the key you gave.".to_string()
    })
}

/// Speaks while a slow hub call goes on (G-283). Silent when the call is quick:
/// the first word comes after `first`, then one every `every`. It stops when
/// dropped. It never claims work while the hub is out of reach, because the
/// client's own notices speak then (G-321).
pub struct Ticker {
    stop: Option<std::sync::mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Ticker {
    pub fn start(
        stats: Option<Arc<Stats>>,
        first: std::time::Duration,
        every: std::time::Duration,
        say: impl Fn(&str) + Send + 'static,
    ) -> Self {
        let Some(stats) = stats else {
            return Self {
                stop: None,
                thread: None,
            };
        };
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let before = stats.snapshot();
        let thread = std::thread::spawn(move || {
            let mut wait = first;
            let mut last = before;
            // A message or a closed channel both mean "finished".
            while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) = rx.recv_timeout(wait) {
                let now = stats.snapshot();
                if let Some(line) = waiting_line(before, last, now) {
                    say(&line);
                }
                last = now;
                wait = every;
            }
        });
        Self {
            stop: Some(tx),
            thread: Some(thread),
        }
    }

    /// The usual timing for a person at a screen.
    pub fn for_person(stats: Option<Arc<Stats>>) -> Self {
        Self::start(
            stats,
            std::time::Duration::from_secs(4),
            std::time::Duration::from_secs(10),
            |m| eprintln!("kibiina: {m}"),
        )
    }
}

impl Drop for Ticker {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Fewer bytes than this between two ticks is a hello or a question, not work
/// worth calling work (a hello to a silent hub is about 100 bytes).
const WORKING: u64 = 1_000;

/// What to say at a tick, given the counts when the call began, at the last
/// tick and now. `None` when a retry notice spoke and nothing moved since.
fn waiting_line(before: StatsSnapshot, last: StatsSnapshot, now: StatsSnapshot) -> Option<String> {
    let used = |s: StatsSnapshot| (s.sent - before.sent) + (s.received - before.received);
    let tail = "Ctrl-C stops it; nothing is lost.";
    if now.retries > last.retries {
        None
    } else if used(now) >= used(last) + WORKING {
        Some(format!(
            "still working with the hub, about {} of data so far. {tail}",
            human_bytes(used(now))
        ))
    } else {
        Some(format!("still waiting for the hub. {tail}"))
    }
}

pub fn human_bytes(n: u64) -> String {
    match n {
        0..=999 => format!("{n} bytes"),
        1_000..=999_999 => format!("{:.1} KB", n as f64 / 1e3),
        _ => format!("{:.1} MB", n as f64 / 1e6),
    }
}

/// When `serve` calls its tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Before the hub takes its first caller. Fill the roster from what is
    /// already on this device; do nothing that waits.
    BeforeListening,
    /// Each round, every `every` seconds.
    Round,
}

/// Start the hub and keep it going. `tick` runs once before listening and then
/// every `every` seconds on this thread (the member's own sync against the same
/// folder), and the hub itself serves on its own threads.
pub fn serve(
    home: &Path,
    o: &HubOpts,
    every: Option<u64>,
    mut tick: impl FnMut(&Roster, &Secrets, Step),
) -> Result<(), String> {
    let token = hub_token(home)?;
    let (hub_secret, psk) = hub_channel(home)?;
    let roster = Arc::new(Roster::open(home.join("hub.roster")).map_err(|e| e.to_string())?);
    let secrets = Arc::new(
        Secrets::open(
            home.join("hub.secrets"),
            kibiina_crypto::channel::public_of(&hub_secret),
            psk,
        )
        .map_err(|e| e.to_string())?,
    );
    // A hub that is also a member lets its own circle decide who may call.
    // A blind hub belongs to the first device through, unless told whose it is.
    let member = every.is_some();
    let expect = o
        .expect
        .as_deref()
        .map(|n| parse_number("--expect", n))
        .transpose()?;
    let shares = shares(home, o)?;
    // Checked before anything starts.
    extra_addresses(&o.addresses, kibiina_net::url::DEFAULT_PORT)?;
    if o.addresses.len() >= kibiina_net::url::MAX_ADDRESSES {
        return Err(format!(
            "--address may be given {} times at most",
            kibiina_net::url::MAX_ADDRESSES - 1
        ));
    }
    if expect.is_some() && (member || o.owner.is_some()) {
        return Err(
            "--expect is for a hub that waits for its owner. Do not give it with --owner or --every"
                .into(),
        );
    }
    let had_owner = !roster.is_empty();
    if let Some(o) = &o.owner {
        let key = kibiina_core::hex::decode_array::<32>(o).map_err(
            |_| "--owner needs the 64 hex digits `kibiina link` printed on the owner's device",
        )?;
        roster.claim(key).map_err(|e| e.to_string())?;
    }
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
    cfg.records_room = o.records_room;
    let share_note = shares_line(&shares);
    cfg.shares = shares;
    cfg.allow_bearer = o.allow_bearer;
    cfg.allowed_hosts = o.allow_hosts.clone();
    cfg.secure = Some(SecureConfig {
        hub_secret,
        secrets: secrets.clone(),
        box_secret: hub_box(home)?,
        roster: roster.clone(),
        claim_open: !member && o.owner.is_none(),
        expect: expect.clone(),
    });
    // The old road sends nothing a watcher can use against a device, but it
    // does show names, sizes and times. Off the network it is only for the
    // browser testbed on this machine.
    cfg.allow_plain = o.plain || addr.ip().is_loopback();
    if o.hidden {
        cfg.discover = Discover::Off;
    }
    let hub = Hub::bind(addr, cfg).map_err(|e| match e.kind() {
        std::io::ErrorKind::AddrInUse => format!(
            "{listen} is already in use. Is a hub already running? Choose another with --listen"
        ),
        _ => format!("cannot start the hub on {listen}: {e}"),
    })?;
    let bound = hub.local_addr();
    // After the port is ours, so a hub that is already running is not left
    // with a file that disagrees with it.
    if o.new_secret {
        forget_secrets(home, &hub_secret, &secrets)?;
        println!("The old secret is gone. Every device links again with the new line below.");
    }
    // A device the circle lists must not be turned away while the first round
    // runs (G-322). Callers that arrive now wait in the queue.
    if every.is_some() {
        tick(&roster, &secrets, Step::BeforeListening);
    }
    let handle = hub.spawn();
    println!(
        "The hub is running. It keeps sealed files in {} and cannot read them.",
        dir.display()
    );
    println!("Listening on {bound}.");
    let answers = handle.find_addr().is_some();
    let shown = if bound.ip().is_loopback() {
        println!(
            "Only this device can reach it. To let your other devices in, stop it and run `kibiina hub --lan`."
        );
        bound
    } else {
        match kibiina_net::lan::best_address() {
            Some(ip) => SocketAddr::new(ip, bound.port()),
            None => bound,
        }
    };
    let u = HubUrl {
        host: shown.ip().to_string(),
        port: shown.port(),
        token: None,
        hub_public: Some(kibiina_crypto::channel::public_of(&hub_secret)),
        others: extra_addresses(&o.addresses, bound.port())?,
    };
    let mut shown_secret = secrets.newest();
    let line = |secret: &[u8; 32]| u.with_token(&kibiina_core::hex::encode(secret));
    println!("On each other device, run:");
    println!("  kibiina link {}", line(&shown_secret));
    println!("The road is encrypted, and only devices the circle lists can use it.");
    if answers {
        println!(
            "If this hub's address changes, a device on the same network finds it again by itself."
        );
    }
    println!("{share_note}");
    if member {
        println!(
            "This device is a member, so its own circle decides who may connect. Removing a device from the circle cuts it off here."
        );
    } else if o.owner.is_some() {
        println!("The owner you named is the only device that may add the others.");
    } else if expect.is_some() && had_owner {
        println!("This hub already has an owner, so --expect changes nothing.");
    } else if expect.is_some() {
        println!(
            "Only the device with the number you gave can become the owner. Its `kibiina sync` then tells this hub which devices the circle has."
        );
    } else {
        println!(
            "The first device to link becomes the owner. Its `kibiina sync` then tells this hub which devices the circle has. Link your own device first."
        );
    }
    println!("The line holds a secret every link needs. Send it only to people you trust.");
    if cfg_plain(o, &bound) {
        let plain = HubUrl {
            hub_public: None,
            ..u.clone()
        };
        println!(
            "Old road, not encrypted, with a shared key (for a browser on this machine): kibiina link {}",
            plain.with_token(&token)
        );
    }
    let _ = std::io::stdout().flush();
    // Say the new line when the secret changed, for a device that joins later.
    let mut say_new_line = || {
        let now = secrets.newest();
        if now != shown_secret {
            shown_secret = now;
            println!("The hub's secret changed. New devices now link with:");
            println!("  kibiina link {}", line(&now));
            let _ = std::io::stdout().flush();
        }
    };
    match every {
        Some(secs) => loop {
            tick(&roster, &secrets, Step::Round);
            say_new_line();
            std::thread::sleep(std::time::Duration::from_secs(secs));
        },
        None => loop {
            std::thread::sleep(std::time::Duration::from_secs(5));
            say_new_line();
            let _ = &handle;
        },
    }
}

/// Point this device at a hub. The address may carry the secret
/// (`khub://KEY:SECRET@host:port`, or `http://TOKEN@host:port` for the old
/// road); it is moved to a private file and the address is kept without it.
pub fn link(p: &mut Profile, home: &Path, address: &str) -> Result<HubUrl, String> {
    let url = HubUrl::parse(address)?;
    let address = url.without_token();
    if let Some(t) = &url.token {
        std::fs::create_dir_all(home).map_err(|e| e.to_string())?;
        let same_hub = p.hub() == Some(address.as_str());
        hub_secret::pasted(p, home, t, same_hub)?;
        // A new line is the newest word on where the hub is.
        if !same_hub {
            AddressBook::forget(&home.join(SEEN));
        }
    } else if hub_secret::newest(home).is_none() {
        return Err("that address has no secret in it. Use the whole line the hub printed".into());
    }
    p.set_hub(&address).map_err(|e| e.to_string())?;
    Ok(url)
}

/// The road to a hub. On the secure road `device_secret` is this device's key,
/// or on a restore the recovery member's.
pub fn hub_road(addr: &str, home: &Path, device_secret: &[u8; 32]) -> Result<Road, String> {
    let c = client(addr, home, device_secret, Retry::default())?
        // A person on a slow link must not face a blank screen (G-283).
        .with_notice(Arc::new(|m| eprintln!("kibiina: {m}")));
    crate::usage::track(c.stats());
    Ok(Road {
        name: format!("the hub at {addr}"),
        stats: Some(c.stats()),
        secret: HubUrl::parse(addr)
            .ok()
            .and_then(|u| u.hub_public)
            .and_then(|k| hub_secret::link_for(home, *device_secret, k).ok())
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
    HttpStore::secure_with_retry(url, link, retry)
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
            let link = hub_secret::link_for(home, *device_secret, hub_public)?;
            secure_client(url, link, home, retry)
        }
        None => {
            let token = hub_secret::newest(home)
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
) -> Result<(kibiina_node::recover::RestoreReport, Option<String>), String> {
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
            return Err(m);
        }
        let report = r.map_err(|e| crate::friendly::plain(&e))?;
        // The hub knows the recovery member and no one else yet. This device
        // has a new key of its own, so the recovery member, which the hub lists
        // as an admin, tells the hub about it now (G-288). Without this the
        // restored device is refused by the hub until another admin device has
        // synced, and with every other device lost that is never.
        let note = recovery.and_then(|s| send_roster(p, home, &s, true));
        // The records hold the newest secret the circle has drawn.
        hub_secret::follow(p, home);
        return Ok((report, note));
    }
    let roads = roads(p, home).map_err(|_| {
        "restore needs --folder <the shared folder> or --hub <the hub's line>".to_string()
    })?;
    let report = p
        .restore(words, roads[0].store.as_ref())
        .map_err(|e| crate::friendly::plain(&e))?;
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
    let link = hub_secret::link_for(home, *secret, hub_public).ok()?;
    let client = secure_client(url, link, home, Retry::default());
    crate::usage::track(client.stats());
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
            hub_secret::answered(home, s);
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Duration;

    fn collect() -> (Arc<Mutex<Vec<String>>>, impl Fn(&str) + Send + 'static) {
        let said = Arc::new(Mutex::new(Vec::new()));
        let sink = said.clone();
        (said, move |m: &str| {
            sink.lock().unwrap().push(m.to_string())
        })
    }

    /// G-283: a quick call says nothing, a slow one says it is still there.
    #[test]
    fn the_ticker_is_silent_when_quick_and_speaks_when_slow() {
        let (said, say) = collect();
        let t = Ticker::start(
            Some(Arc::new(Stats::default())),
            Duration::from_secs(30),
            Duration::from_secs(30),
            say,
        );
        drop(t);
        assert!(said.lock().unwrap().is_empty());

        let (said, say) = collect();
        let t = Ticker::start(
            Some(Arc::new(Stats::default())),
            Duration::from_millis(30),
            Duration::from_millis(30),
            say,
        );
        std::thread::sleep(Duration::from_millis(200));
        drop(t);
        let said = said.lock().unwrap();
        assert!(said.len() >= 2, "{said:?}");
        assert!(said[0].contains("still waiting for the hub"), "{}", said[0]);
    }

    /// G-321: while the hub cannot be reached nothing says work is going on.
    #[test]
    fn a_hub_that_is_down_is_never_called_working() {
        let at = |sent, received, retries| StatsSnapshot {
            sent,
            received,
            retries,
            requests: 0,
        };
        let start = at(100, 100, 0);
        // Nothing has moved: waiting, not working.
        let l = waiting_line(start, start, start).unwrap();
        assert!(l.contains("waiting") && !l.contains("working"), "{l}");
        // A retry since the last tick: the client's notice already spoke.
        assert_eq!(waiting_line(start, start, at(100, 100, 1)), None);
        // A hello went out and failed: still a retry, still silent.
        assert_eq!(waiting_line(start, start, at(300, 100, 1)), None);
        // Bytes moving: working, with what this call used.
        let l = waiting_line(start, start, at(600, 1_600, 0)).unwrap();
        assert!(
            l.contains("still working with the hub") && l.contains("2.0 KB"),
            "{l}"
        );
        // A hello that nothing answered is not work.
        let l = waiting_line(start, start, at(202, 100, 0)).unwrap();
        assert!(l.contains("waiting"), "{l}");
        // Then the link goes quiet: waiting again.
        let now = at(600, 1_600, 0);
        assert!(waiting_line(start, now, now).unwrap().contains("waiting"));
    }

    /// G-322: the roster is filled, and the hub is not yet answering, when the
    /// first step runs. A listed device is never refused for being early.
    #[test]
    fn the_roster_is_in_place_before_the_hub_takes_a_caller() {
        let dir = std::env::temp_dir().join(format!("kibiina-hub-first-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let home = dir.clone();
        // `serve` never returns, so it runs on a thread the test leaves behind.
        std::thread::spawn(move || {
            let o = HubOpts {
                listen: Some("127.0.0.1:0".into()),
                ..HubOpts::default()
            };
            let _ = serve(&home, &o, Some(3600), |_, _, step| {
                let _ = tx.send(step);
                if step == Step::Round {
                    // A first round that never ends.
                    std::thread::sleep(Duration::from_secs(3600));
                }
            });
        });
        let wait = Duration::from_secs(20);
        assert_eq!(rx.recv_timeout(wait).unwrap(), Step::BeforeListening);
        assert_eq!(rx.recv_timeout(wait).unwrap(), Step::Round);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extra_addresses_take_the_hubs_port_unless_given_one() {
        let got = extra_addresses(
            &[
                "hub.example".into(),
                "192.168.2.1:9".into(),
                "fd00::1".into(),
                "[fd00::2]".into(),
                "[fd00::3]:9".into(),
            ],
            8787,
        )
        .unwrap();
        let want = [
            ("hub.example", 8787),
            ("192.168.2.1", 9),
            ("fd00::1", 8787),
            ("fd00::2", 8787),
            ("fd00::3", 9),
        ];
        assert_eq!(got, want.map(|(h, p)| (h.to_string(), p)));
        for bad in ["", "a b", "a,b", "key@host", "host:0", "http://host"] {
            assert!(extra_addresses(&[bad.into()], 8787).is_err(), "{bad}");
        }
    }

    /// A folder road has no counter, so there is nothing to say about data.
    #[test]
    fn the_ticker_does_nothing_without_a_hub() {
        let (said, say) = collect();
        let t = Ticker::start(
            None,
            Duration::from_millis(1),
            Duration::from_millis(1),
            say,
        );
        std::thread::sleep(Duration::from_millis(30));
        drop(t);
        assert!(said.lock().unwrap().is_empty());
    }

    /// G-142: the number is short enough to type, comes back as typed, and
    /// anything too short to be safe is refused.
    #[test]
    fn a_hub_number_reads_back_as_typed() {
        let mut key = [0u8; 32];
        key[..8].copy_from_slice(&[0x1a, 0x2b, 0x3c, 0x4d, 0x5e, 0x6f, 0x70, 0x81]);
        let shown = hub_number(&key);
        assert_eq!(shown, "1a2b-3c4d-5e6f-7081");
        for typed in [shown.as_str(), "1A2B 3C4D 5E6F 7081", "1a2b3c4d5e6f7081"] {
            assert_eq!(
                parse_number("--expect", typed).unwrap(),
                key[..8],
                "{typed}"
            );
        }
        assert_eq!(
            parse_number("--expect", &kibiina_core::hex::encode(&key)).unwrap(),
            key
        );
        for bad in ["", "1a2b-3c4d", "1a2b-3c4d-5e6f-708", "zz2b-3c4d-5e6f-7081"] {
            assert!(parse_number("--expect", bad).is_err(), "{bad}");
        }
    }
}
