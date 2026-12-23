//! The roster: which devices a hub talks to (ADR-0023).
//!
//! Each entry is a device's agreement public key, the same key the circle log
//! lists for it, and a level. An `admin` may replace the roster. A `member` may
//! store and fetch. A device that is not here gets no answer at all.
//!
//! The hub is blind and cannot read the circle, so it does not work the roster
//! out. A device that does hold the circle (an admin's, or the hub's own when
//! it runs as a member) works it out from the control log and sends it. Removing
//! a device from the circle therefore cuts it off the hub the next time any
//! admin device syncs.
//!
//! Two rules keep the roster honest without a clock, which a cheap phone may
//! have wrong:
//!
//! * **A roster has a version, and only a higher one replaces it.** The version
//!   is the number of control entries the sender holds, which only grows. An old
//!   roster, sent again, is refused. The one exception (ADR-0047): at the same
//!   version, with the same devices, an admin may raise a level. That is how a
//!   list made by an older command gets the recovery member as an admin.
//! * **A roster must keep at least one admin**, so a mistake cannot lock every
//!   device out of managing the hub.
//!
//! A hub that has no roster yet belongs to the first device that completes the
//! handshake (it must hold the link line to get that far) unless the person who
//! starts the hub names an owner.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::RwLock;

use kibiina_core::hex;

/// The most devices on one roster. A circle is a handful of devices.
pub const MAX_DEVICES: usize = 512;
/// The largest roster body the hub reads.
pub const MAX_BODY: u64 = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Member,
    Admin,
}

impl Level {
    fn word(self) -> &'static str {
        match self {
            Level::Member => "member",
            Level::Admin => "admin",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum RosterError {
    /// A roster with this version or a higher one is already held.
    Stale { held: u64 },
    /// The change is not allowed: no admin left, too many devices, not an admin.
    Refused(&'static str),
    /// The text is not a roster.
    Bad(&'static str),
}

#[derive(Debug, Default, Clone)]
struct Inner {
    version: u64,
    devices: BTreeMap<[u8; 32], Level>,
}

/// The roster a hub holds, in memory and, when it has a path, in a file.
pub struct Roster {
    path: Option<PathBuf>,
    inner: RwLock<Inner>,
}

impl Roster {
    pub fn in_memory() -> Self {
        Self {
            path: None,
            inner: RwLock::new(Inner::default()),
        }
    }

    /// Load the roster at `path`, or start empty when there is none yet.
    pub fn open(path: impl Into<PathBuf>) -> io::Result<Self> {
        let path = path.into();
        let inner = match fs::read_to_string(&path) {
            Ok(t) => parse(&t).map_err(|e| {
                io::Error::new(io::ErrorKind::InvalidData, format!("roster: {e:?}"))
            })?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Inner::default(),
            Err(e) => return Err(e),
        };
        Ok(Self {
            path: Some(path),
            inner: RwLock::new(inner),
        })
    }

    pub fn level(&self, device: &[u8; 32]) -> Option<Level> {
        self.inner.read().unwrap().devices.get(device).copied()
    }

    pub fn version(&self) -> u64 {
        self.inner.read().unwrap().version
    }

    pub fn len(&self) -> usize {
        self.inner.read().unwrap().devices.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Name the owner of a hub that has no roster. False when it already has one.
    pub fn claim(&self, owner: [u8; 32]) -> io::Result<bool> {
        let mut g = self.inner.write().unwrap();
        if !g.devices.is_empty() {
            return Ok(false);
        }
        g.devices.insert(owner, Level::Admin);
        self.save(&g)?;
        Ok(true)
    }

    /// Replace the roster. `by` is the admin who sent it, or `None` for the
    /// device that runs the hub, which needs no one's leave.
    pub fn replace(
        &self,
        by: Option<&[u8; 32]>,
        version: u64,
        devices: Vec<([u8; 32], Level)>,
    ) -> Result<(), RosterError> {
        if devices.len() > MAX_DEVICES {
            return Err(RosterError::Refused("too many devices"));
        }
        let mut g = self.inner.write().unwrap();
        if let Some(who) = by
            && g.devices.get(who) != Some(&Level::Admin)
        {
            return Err(RosterError::Refused("only an admin can change the roster"));
        }
        let map: BTreeMap<[u8; 32], Level> = devices.into_iter().collect();
        // The runner of the hub may send the same version again (a no-op or a
        // fix). Anyone over the wire must send a higher one, or the same list
        // with a level raised: never a device added or dropped, and never a
        // level lowered.
        let ok = if by.is_some() {
            version > g.version || (version == g.version && only_raises(&g.devices, &map))
        } else {
            version >= g.version
        };
        if !ok {
            return Err(RosterError::Stale { held: g.version });
        }
        if !map.values().any(|l| *l == Level::Admin) {
            return Err(RosterError::Refused("a roster needs at least one admin"));
        }
        let next = Inner {
            version,
            devices: map,
        };
        self.save(&next)
            .map_err(|_| RosterError::Refused("the hub could not save the roster"))?;
        *g = next;
        Ok(())
    }

    /// The roster as text, for a device that asks.
    pub fn text(&self) -> String {
        render(&self.inner.read().unwrap())
    }

    fn save(&self, inner: &Inner) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, render(inner))?;
        kibiina_sync::place::replace(&tmp, path)
    }
}

/// The same devices, and no level lower than it was.
fn only_raises(held: &BTreeMap<[u8; 32], Level>, new: &BTreeMap<[u8; 32], Level>) -> bool {
    held.len() == new.len() && held.iter().all(|(k, l)| new.get(k).is_some_and(|n| n >= l))
}

/// The body of a roster call: one `<64 hex> <admin|member>` line each.
pub fn render_devices(devices: &[([u8; 32], Level)]) -> String {
    let mut s = String::new();
    for (d, l) in devices {
        s.push_str(&format!("{} {}\n", hex::encode(d), l.word()));
    }
    s
}

pub fn parse_devices(text: &str) -> Result<Vec<([u8; 32], Level)>, RosterError> {
    let mut out = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let (h, w) = line
            .trim()
            .split_once(' ')
            .ok_or(RosterError::Bad("a line is `<key> <level>`"))?;
        let key = hex::decode_array::<32>(h).map_err(|_| RosterError::Bad("a key is not hex"))?;
        let level = match w.trim() {
            "admin" => Level::Admin,
            "member" => Level::Member,
            _ => return Err(RosterError::Bad("a level is admin or member")),
        };
        // One line per device. A key named twice with two levels would be read
        // by whichever reader took the last line, and the text would mean two
        // things (G-225).
        if out.iter().any(|(k, _)| *k == key) {
            return Err(RosterError::Bad("a device is named twice"));
        }
        out.push((key, level));
        if out.len() > MAX_DEVICES {
            return Err(RosterError::Bad("too many devices"));
        }
    }
    Ok(out)
}

fn render(i: &Inner) -> String {
    let devices: Vec<_> = i.devices.iter().map(|(k, l)| (*k, *l)).collect();
    format!(
        "kibiina-roster 1\nversion {}\n{}",
        i.version,
        render_devices(&devices)
    )
}

fn parse(text: &str) -> Result<Inner, RosterError> {
    let mut lines = text.lines();
    if lines.next() != Some("kibiina-roster 1") {
        return Err(RosterError::Bad("not a roster file"));
    }
    let version = lines
        .next()
        .and_then(|l| l.strip_prefix("version "))
        .and_then(|v| v.trim().parse().ok())
        .ok_or(RosterError::Bad("the version is missing"))?;
    let rest: Vec<&str> = lines.collect();
    let devices: BTreeMap<[u8; 32], Level> = parse_devices(&rest.join("\n"))?.into_iter().collect();
    // `replace` never writes a roster with devices and no admin, so a file that
    // has one was edited by hand, and no device could ever manage this hub.
    if !devices.is_empty() && !devices.values().any(|l| *l == Level::Admin) {
        return Err(RosterError::Bad("a roster needs at least one admin"));
    }
    Ok(Inner { version, devices })
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: [u8; 32] = [1; 32];
    const B: [u8; 32] = [2; 32];
    const C: [u8; 32] = [3; 32];

    #[test]
    fn the_first_claim_wins_and_only_once() {
        let r = Roster::in_memory();
        assert!(r.claim(A).unwrap());
        assert!(!r.claim(B).unwrap());
        assert_eq!(r.level(&A), Some(Level::Admin));
        assert_eq!(r.level(&B), None);
    }

    #[test]
    fn only_an_admin_replaces_and_only_with_a_higher_version() {
        let r = Roster::in_memory();
        r.claim(A).unwrap();
        r.replace(Some(&A), 3, vec![(A, Level::Admin), (B, Level::Member)])
            .unwrap();
        assert_eq!(r.level(&B), Some(Level::Member));
        // A member cannot.
        assert_eq!(
            r.replace(Some(&B), 9, vec![(B, Level::Admin)]),
            Err(RosterError::Refused("only an admin can change the roster"))
        );
        // An old or equal version, sent again, is refused.
        assert_eq!(
            r.replace(Some(&A), 3, vec![(A, Level::Admin)]),
            Err(RosterError::Stale { held: 3 })
        );
        assert_eq!(
            r.replace(Some(&A), 2, vec![(A, Level::Admin)]),
            Err(RosterError::Stale { held: 3 })
        );
        // A newer one removes B.
        r.replace(Some(&A), 4, vec![(A, Level::Admin)]).unwrap();
        assert_eq!(r.level(&B), None);
    }

    #[test]
    fn a_roster_always_keeps_an_admin() {
        let r = Roster::in_memory();
        r.claim(A).unwrap();
        assert_eq!(
            r.replace(Some(&A), 2, vec![(B, Level::Member)]),
            Err(RosterError::Refused("a roster needs at least one admin"))
        );
        assert_eq!(r.level(&A), Some(Level::Admin));
    }

    #[test]
    fn the_runner_of_the_hub_may_resend_a_version() {
        let r = Roster::in_memory();
        r.replace(None, 5, vec![(A, Level::Admin)]).unwrap();
        r.replace(None, 5, vec![(A, Level::Admin), (C, Level::Member)])
            .unwrap();
        assert_eq!(r.level(&C), Some(Level::Member));
        assert_eq!(
            r.replace(None, 4, vec![(A, Level::Admin)]),
            Err(RosterError::Stale { held: 5 })
        );
    }

    #[test]
    fn it_survives_a_restart_and_rejects_damage() {
        let dir = std::env::temp_dir().join(format!("kib-roster-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("hub.roster");
        let r = Roster::open(&path).unwrap();
        assert!(r.is_empty());
        r.replace(None, 7, vec![(A, Level::Admin), (B, Level::Member)])
            .unwrap();
        let again = Roster::open(&path).unwrap();
        assert_eq!(again.version(), 7);
        assert_eq!(again.level(&B), Some(Level::Member));
        fs::write(&path, "kibiina-roster 1\nversion 1\nzz admin\n").unwrap();
        assert!(Roster::open(&path).is_err());
        // G-225: devices and no admin is a roster nobody can manage.
        fs::write(
            &path,
            format!("kibiina-roster 1\nversion 1\n{} member\n", hex::encode(&B)),
        )
        .unwrap();
        assert!(Roster::open(&path).is_err());
        // An empty roster (a hub with no owner yet) is fine.
        fs::write(&path, "kibiina-roster 1\nversion 0\n").unwrap();
        assert!(Roster::open(&path).unwrap().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    /// G-298: a hub whose list was made by an older command holds the recovery
    /// member as a member. An admin with no circle change sends the same
    /// version with that one level raised.
    #[test]
    fn an_admin_may_raise_a_level_at_the_same_version_and_nothing_else() {
        let r = Roster::in_memory();
        r.claim(A).unwrap();
        r.replace(Some(&A), 3, vec![(A, Level::Admin), (B, Level::Member)])
            .unwrap();
        let stale = Err(RosterError::Stale { held: 3 });
        // Not a new device, not a missing one, not an older version.
        let more = vec![(A, Level::Admin), (B, Level::Admin), (C, Level::Member)];
        assert_eq!(r.replace(Some(&A), 3, more), stale);
        assert_eq!(r.replace(Some(&A), 3, vec![(A, Level::Admin)]), stale);
        assert_eq!(
            r.replace(Some(&A), 2, vec![(A, Level::Admin), (B, Level::Admin)]),
            stale
        );
        r.replace(Some(&A), 3, vec![(A, Level::Admin), (B, Level::Admin)])
            .unwrap();
        assert_eq!(r.level(&B), Some(Level::Admin));
        // Lowering needs a higher version, so the old list cannot come back.
        assert_eq!(
            r.replace(Some(&A), 3, vec![(A, Level::Admin), (B, Level::Member)]),
            stale
        );
    }

    #[test]
    fn the_body_round_trips() {
        let d = vec![(A, Level::Admin), (B, Level::Member)];
        assert_eq!(parse_devices(&render_devices(&d)).unwrap(), d);
        assert!(parse_devices("nonsense").is_err());
        // G-225: the same device twice is refused, not resolved by order.
        let k = hex::encode(&A);
        assert!(parse_devices(&format!("{k} admin\n{k} member\n")).is_err());
        assert!(parse_devices(&format!("{} root", hex::encode(&A))).is_err());
    }
}
