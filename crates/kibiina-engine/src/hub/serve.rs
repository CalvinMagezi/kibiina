//! Serving a hub: its own keys and secrets, the folder it serves, and the
//! link line other devices paste.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kibiina_core::crypto::Entropy;
use kibiina_net::{
    Discover, Hub, HubConfig, HubHandle, HubKem, HubUrl, Roster, Secrets, SecureConfig, Shares,
};

use super::{DEFAULT_LISTEN, LAN_LISTEN, read_secret, write_secret};

/// What was asked of the hub.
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
    /// This hub is on the open internet (ADR-0056). The first of `addresses`
    /// is where devices reach it.
    pub public: bool,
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

/// A 32 byte key of the hub's own, made once: `hub.box`, which a new link
/// secret is sealed to (ADR-0043), and `hub.kem`, the post-quantum key of the
/// hello (ADR-0056).
fn own_key(home: &Path, name: &str) -> Result<[u8; 32], String> {
    let path = home.join(name);
    if let Some(t) = read_secret(&path) {
        return kibiina_core::hex::decode_array::<32>(&t).map_err(|_| format!("{name} is damaged"));
    }
    std::fs::create_dir_all(home).map_err(|e| e.to_string())?;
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

/// The `--address` values are well formed and not too many.
fn check_addresses(o: &HubOpts) -> Result<(), String> {
    extra_addresses(&o.addresses, kibiina_net::url::DEFAULT_PORT)?;
    // A public hub's line holds only what was given. Another hub's line starts
    // with the address found here.
    let most = if o.public {
        kibiina_net::url::MAX_ADDRESSES
    } else {
        kibiina_net::url::MAX_ADDRESSES - 1
    };
    if o.addresses.len() > most {
        return Err(format!("--address may be given {most} times at most"));
    }
    if o.public && o.addresses.is_empty() {
        return Err("--public needs --address with the name or address your devices reach this machine at, for example --address hub.example".into());
    }
    Ok(())
}

/// The link line, without its secret.
fn shown_url(
    o: &HubOpts,
    bound: SocketAddr,
    hub_secret: &[u8; 32],
    kem: [u8; 16],
) -> Result<HubUrl, String> {
    let mut given = extra_addresses(&o.addresses, bound.port())?;
    // A public machine often cannot see its own public address, so it is
    // never guessed.
    let (host, port) = if o.public && !given.is_empty() {
        given.remove(0)
    } else {
        let shown = if bound.ip().is_loopback() {
            bound
        } else {
            match kibiina_net::lan::best_address() {
                Some(ip) => SocketAddr::new(ip, bound.port()),
                None => bound,
            }
        };
        (shown.ip().to_string(), shown.port())
    };
    Ok(HubUrl {
        host,
        port,
        token: None,
        hub_public: Some(kibiina_crypto::channel::public_of(hub_secret)),
        kem: Some(kem),
        others: given,
    })
}

/// The link line of a hub that has been started before, with its newest
/// secret, without starting anything or writing anything. For a hub that runs
/// as a service, so the line never has to go to its log.
pub fn line(home: &Path, o: &HubOpts) -> Result<String, String> {
    check_addresses(o)?;
    let missing = || "no hub has been started in this folder yet".to_string();
    if read_secret(&home.join("hub.channel")).is_none() {
        return Err(missing());
    }
    let kem = read_secret(&home.join("hub.kem")).ok_or_else(missing)?;
    let (hub_secret, psk) = hub_channel(home)?;
    let kem = kibiina_core::hex::decode_array::<32>(&kem).map_err(|_| "hub.kem is damaged")?;
    let secrets = Secrets::open(
        home.join("hub.secrets"),
        kibiina_crypto::channel::public_of(&hub_secret),
        psk,
    )
    .map_err(|e| e.to_string())?;
    let listen = o.listen.as_deref().unwrap_or(if o.lan || o.public {
        LAN_LISTEN
    } else {
        DEFAULT_LISTEN
    });
    let bound: SocketAddr = listen
        .parse()
        .map_err(|_| format!("--listen needs an address like 127.0.0.1:8787, not {listen:?}"))?;
    if bound.port() == 0 {
        // Nothing is bound here, so the port cannot be found out.
        return Err(
            "--show-line needs the port the hub listens on, so --listen cannot end in :0".into(),
        );
    }
    let url = shown_url(o, bound, &hub_secret, HubKem::new(kem).fingerprint())?;
    Ok(url.with_token(&kibiina_core::hex::encode(&secrets.newest())))
}

/// Where a hub keeps its files.
pub fn store_dir(home: &Path, o: &HubOpts) -> PathBuf {
    o.dir.clone().unwrap_or_else(|| home.join("hub-store"))
}

/// A hub that is running, and what to tell people about it.
pub struct Started {
    pub handle: HubHandle,
    pub roster: Arc<Roster>,
    pub secrets: Arc<Secrets>,
    /// The folder of sealed files.
    pub dir: PathBuf,
    pub bound: SocketAddr,
    /// The link line without its secret.
    pub url: HubUrl,
    /// The newest secret when the hub started.
    pub secret: [u8; 32],
    /// What each member device may store in 30 days, of pictures and of
    /// records. 0 is no limit.
    pub shares: (u64, u64),
    /// The most the hub stores.
    pub limit_bytes: u64,
    /// It had an owner before this start.
    pub had_owner: bool,
    /// The old secret was thrown away, as asked.
    pub forgot: bool,
    /// The old road's shared key, when the hub serves that road.
    pub plain_token: Option<String>,
}

impl Started {
    /// What another device pastes, with `secret` in it.
    pub fn line(&self, secret: &[u8; 32]) -> String {
        self.url.with_token(&kibiina_core::hex::encode(secret))
    }

    /// The line for the old road, which is not encrypted.
    pub fn plain_line(&self) -> Option<String> {
        let plain = HubUrl {
            hub_public: None,
            ..self.url.clone()
        };
        self.plain_token.as_ref().map(|t| plain.with_token(t))
    }
}

/// Start a hub. `member` says this device is in the circle the hub serves, so
/// the circle decides who may call. `before` runs after the port is ours and
/// before the first caller: fill the roster there from what is already on this
/// device, and do nothing that waits.
pub fn start(
    home: &Path,
    o: &HubOpts,
    member: bool,
    before: impl FnOnce(&Roster, &Secrets),
) -> Result<Started, String> {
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
    let expect = o
        .expect
        .as_deref()
        .map(|n| parse_number("--expect", n))
        .transpose()?;
    let shares = shares(home, o)?;
    // Checked before anything starts.
    check_addresses(o)?;
    if o.public {
        if o.plain || o.allow_bearer {
            return Err(
                "--public serves only the encrypted road. Leave out --plain and --allow-bearer"
                    .into(),
            );
        }
        if roster.is_empty() && !member && o.owner.is_none() && expect.is_none() {
            return Err("a public hub must know whose it is before it starts. Give --expect with the number `kibiina status` shows on your own device (or --owner, or --every)".into());
        }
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
    let kem_secret = own_key(home, "hub.kem")?;
    let dir = store_dir(home, o);
    let listen = o.listen.as_deref().unwrap_or(if o.lan || o.public {
        LAN_LISTEN
    } else {
        DEFAULT_LISTEN
    });
    let addr: SocketAddr = listen
        .parse()
        .map_err(|_| format!("--listen needs an address like 127.0.0.1:8787, not {listen:?}"))?;
    let mut cfg = HubConfig::new(&dir, &token);
    if let Some(m) = o.max_bytes {
        cfg.max_bytes = m;
    }
    cfg.records_room = o.records_room;
    let kept = (shares.pictures, shares.records);
    cfg.shares = shares;
    cfg.allow_bearer = o.allow_bearer;
    cfg.allowed_hosts = o.allow_hosts.clone();
    cfg.secure = Some(SecureConfig {
        hub_secret,
        secrets: secrets.clone(),
        box_secret: own_key(home, "hub.box")?,
        roster: roster.clone(),
        claim_open: !member && o.owner.is_none(),
        expect: expect.clone(),
        kem_secret: Some(kem_secret),
        // On the home network a device linked by an older line still gets in.
        require_pq: o.public,
    });
    cfg.public = o.public;
    // The old road sends nothing a watcher can use against a device, but it
    // does show names, sizes and times. Off the network it is only for the
    // browser testbed on this machine.
    cfg.allow_plain = !o.public && (o.plain || addr.ip().is_loopback());
    if o.hidden || o.public {
        cfg.discover = Discover::Off;
    }
    let cfg_limit = cfg.max_bytes;
    let plain = !o.public && (o.plain || addr.ip().is_loopback());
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
    }
    // A device the circle lists must not be turned away while the first round
    // runs (G-322). Callers that arrive now wait in the queue.
    before(&roster, &secrets);
    let limit_bytes = cfg_limit;
    let plain_token = plain.then(|| token.clone());
    let handle = hub.spawn();
    let url = shown_url(o, bound, &hub_secret, HubKem::new(kem_secret).fingerprint())?;
    let secret = secrets.newest();
    Ok(Started {
        handle,
        roster,
        secrets,
        dir,
        bound,
        url,
        secret,
        shares: kept,
        limit_bytes,
        had_owner,
        forgot: o.new_secret,
        plain_token,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// G-322: the roster is filled, and the hub is not yet answering, when the
    /// first step runs. A listed device is never refused for being early.
    #[test]
    fn the_roster_is_in_place_before_the_hub_takes_a_caller() {
        let dir = std::env::temp_dir().join(format!("kibiina-hub-first-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let o = HubOpts {
            listen: Some("127.0.0.1:0".into()),
            ..HubOpts::default()
        };
        let hub = start(&dir, &o, true, |_, _| {
            // A first round that takes a while.
            std::thread::sleep(Duration::from_millis(50));
            let _ = tx.send(());
        })
        .unwrap();
        // It ran before `start` returned, so before the first caller.
        rx.try_recv().unwrap();
        hub.handle.stop();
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
