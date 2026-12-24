//! Control payloads and the membership rules. See `spec/02-circle-and-membership.md`.
//!
//! The rules are a pure function of the control entries a replica holds, so two
//! replicas holding the same entries agree. Nothing here reads a clock or does
//! I/O. The protocol parses *control* payloads only; data payloads stay opaque
//! (ADR-0004).

use std::collections::{BTreeMap, BTreeSet};

use crate::cbor::{Dec, Enc};
use crate::entry::{Entry, EntryClass, Header};
use crate::error::Error;
use crate::ids::{DeviceId, EntryId, Epoch};
use crate::log::Log;
use crate::role::{KIND_HEARTBEAT, Role};
use crate::suite::{AgreementPublic, MAX_AGREEMENT_LEN, check_public};

pub const KIND_CREATE: &str = "circle.create";
pub const KIND_ADD: &str = "member.add";
pub const KIND_REMOVE: &str = "member.remove";
pub const KIND_PIN: &str = "member.pin";
pub const KIND_ROLE: &str = "role.change";
pub const KIND_ROTATE: &str = "epoch.rotate";
pub const KIND_STORE: &str = "store.config";
pub const KIND_RECOVERY: &str = "recovery.replace";
pub const KIND_CARRY: &str = "epoch.carry";

/// At most this many admins besides the recovery member (spec 02, v0 limit).
pub const MAX_ADMINS: usize = 3;
const MAX_LABEL: usize = 64;
const MAX_KINDS: u64 = 64;
const MAX_SEALED_LIST: u64 = 256;
/// At most this many valid rotations name one epoch. Admins who remove someone
/// at the same time each write one (ADR-0030); more than this is spam.
pub const MAX_ROTATIONS_PER_EPOCH: usize = 8;
/// At most this many keys in one `epoch.carry`. Each is a hybrid box of about
/// 1.2 KB, so one carry stays well inside an entry. A device with more missing
/// keys is given them over several syncs, newest epoch first (ADR-0031).
pub const MAX_CARRY_KEYS: usize = 32;
// Room for one hybrid sealed key (1,193 bytes for a 32 byte key) with margin.
const MAX_SEALED: usize = 2048;

/// A hash of an epoch key under its own label (see `seal::key_check`). It says
/// which of an epoch's keys a sealed box holds without giving the key away
/// (ADR-0039).
pub type KeyCheck = [u8; 32];

/// The keys one carry hands over: each one's epoch and, when named, its check.
pub type CarriedKeys = Vec<(Epoch, Option<KeyCheck>)>;

/// A parsed control payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Control {
    Create {
        /// Names the circle for humans ("farm").
        tag: String,
        creator_agreement: AgreementPublic,
        recovery: DeviceId,
        recovery_agreement: AgreementPublic,
        /// Epoch 0 key sealed to the creator and the recovery member.
        sealed_keys: Vec<(DeviceId, Vec<u8>)>,
    },
    Add {
        device: DeviceId,
        agreement: AgreementPublic,
        role: Role,
        label: String,
        allowed_kinds: Vec<String>,
        /// Epoch keys sealed to the new member, one per key it may read.
        sealed_keys: Vec<(Epoch, Vec<u8>)>,
        /// The check of each key, in the order of `sealed_keys`. Empty in an
        /// entry written before ADR-0039.
        checks: Vec<KeyCheck>,
    },
    Remove {
        device: DeviceId,
        /// Last seq of that device the admin has seen.
        pin: u64,
        new_epoch: Epoch,
    },
    Pin {
        device: DeviceId,
        pin: u64,
        reason: String,
    },
    RoleChange {
        device: DeviceId,
        role: Role,
        allowed_kinds: Vec<String>,
        /// The new role applies to entries above this seq.
        pin: u64,
    },
    Rotate {
        new_epoch: Epoch,
        /// New key sealed to every remaining member.
        sealed_keys: Vec<(DeviceId, Vec<u8>)>,
        /// The check of the new key. None in an entry written before ADR-0039.
        check: Option<KeyCheck>,
    },
    StoreConfig {
        sealed: Vec<u8>,
    },
    /// Hand one member the keys of epochs it was never given: it was admitted
    /// while another admin changed the key, so records written in between are
    /// sealed under keys it does not hold (ADR-0031, G-179).
    Carry {
        device: DeviceId,
        /// Epoch keys sealed to that one member.
        sealed_keys: Vec<(Epoch, Vec<u8>)>,
        /// As in `Add`.
        checks: Vec<KeyCheck>,
    },
    /// Make new recovery words count and the old ones stop: the old recovery
    /// member is closed with a pin and a new one takes its place (G-034).
    RecoveryReplace {
        device: DeviceId,
        agreement: AgreementPublic,
        /// Last seq of the old recovery member the admin has seen.
        pin: u64,
    },
}

fn role_code(r: Role) -> u64 {
    match r {
        Role::Admin => 0,
        Role::Writer => 1,
        Role::Contributor => 2,
        Role::Reader => 3,
    }
}

fn role_from(code: u64) -> Result<Role, Error> {
    Ok(match code {
        0 => Role::Admin,
        1 => Role::Writer,
        2 => Role::Contributor,
        3 => Role::Reader,
        _ => return Err(Error::BadEncoding("unknown role")),
    })
}

fn put_kinds(e: &mut Enc, kinds: &[String]) {
    e.array(kinds.len() as u64);
    for k in kinds {
        e.text(k);
    }
}

fn get_kinds(d: &mut Dec) -> Result<Vec<String>, Error> {
    let n = d.array()?;
    if n > MAX_KINDS {
        return Err(Error::BadEncoding("too many kinds"));
    }
    (0..n)
        .map(|_| d.text(crate::codec::MAX_KIND).map(str::to_string))
        .collect()
}

fn put_by_device(e: &mut Enc, v: &[(DeviceId, Vec<u8>)]) {
    e.array(v.len() as u64);
    for (d, s) in v {
        e.array(2).bytes(&d.0).bytes(s);
    }
}

fn put_by_epoch(e: &mut Enc, v: &[(Epoch, Vec<u8>)]) {
    e.array(v.len() as u64);
    for (epoch, s) in v {
        e.array(2).uint(u64::from(epoch.0)).bytes(s);
    }
}

fn get_by_epoch(d: &mut Dec, max: u64) -> Result<Vec<(Epoch, Vec<u8>)>, Error> {
    let n = d.array()?;
    if n > max {
        return Err(Error::BadEncoding("too many sealed keys"));
    }
    (0..n)
        .map(|_| {
            if d.array()? != 2 {
                return Err(Error::BadEncoding("sealed key pair"));
            }
            let epoch =
                u32::try_from(d.uint()?).map_err(|_| Error::BadEncoding("epoch too large"))?;
            Ok((Epoch(epoch), d.bytes(MAX_SEALED)?.to_vec()))
        })
        .collect()
}

fn put_checks(e: &mut Enc, v: &[KeyCheck]) {
    e.array(v.len() as u64);
    for c in v {
        e.bytes(c);
    }
}

/// One check for each of `n` sealed keys. An empty list is not written at all,
/// so it is refused here: every payload keeps one byte string.
fn get_checks(d: &mut Dec, n: usize) -> Result<Vec<KeyCheck>, Error> {
    let count = d.array()?;
    if count == 0 || count != n as u64 {
        return Err(Error::BadEncoding("one check for each sealed key"));
    }
    (0..count).map(|_| d.bytes_exact::<32>()).collect()
}

/// An agreement key on the wire: the suite byte, then the key (ADR-0019).
fn get_agreement(d: &mut Dec) -> Result<AgreementPublic, Error> {
    let key = d.bytes(MAX_AGREEMENT_LEN)?.to_vec();
    check_public(&key)?;
    Ok(key)
}

fn get_by_device(d: &mut Dec) -> Result<Vec<(DeviceId, Vec<u8>)>, Error> {
    let n = d.array()?;
    if n > MAX_SEALED_LIST {
        return Err(Error::BadEncoding("too many sealed keys"));
    }
    (0..n)
        .map(|_| {
            if d.array()? != 2 {
                return Err(Error::BadEncoding("sealed key pair"));
            }
            Ok((
                DeviceId(d.bytes_exact::<32>()?),
                d.bytes(MAX_SEALED)?.to_vec(),
            ))
        })
        .collect()
}

impl Control {
    /// The entry `kind` this payload belongs to.
    pub fn kind(&self) -> &'static str {
        match self {
            Control::Create { .. } => KIND_CREATE,
            Control::Add { .. } => KIND_ADD,
            Control::Remove { .. } => KIND_REMOVE,
            Control::Pin { .. } => KIND_PIN,
            Control::RoleChange { .. } => KIND_ROLE,
            Control::Rotate { .. } => KIND_ROTATE,
            Control::StoreConfig { .. } => KIND_STORE,
            Control::RecoveryReplace { .. } => KIND_RECOVERY,
            Control::Carry { .. } => KIND_CARRY,
        }
    }

    /// Canonical bytes of the payload.
    pub fn encode(&self) -> Vec<u8> {
        let mut e = Enc::new();
        match self {
            Control::Create {
                tag,
                creator_agreement,
                recovery,
                recovery_agreement,
                sealed_keys,
            } => {
                e.array(5)
                    .text(tag)
                    .bytes(creator_agreement)
                    .bytes(&recovery.0);
                e.bytes(recovery_agreement);
                put_by_device(&mut e, sealed_keys);
            }
            Control::Add {
                device,
                agreement,
                role,
                label,
                allowed_kinds,
                sealed_keys,
                checks,
            } => {
                e.array(if checks.is_empty() { 6 } else { 7 })
                    .bytes(&device.0)
                    .bytes(agreement)
                    .uint(role_code(*role));
                e.text(label);
                put_kinds(&mut e, allowed_kinds);
                put_by_epoch(&mut e, sealed_keys);
                if !checks.is_empty() {
                    put_checks(&mut e, checks);
                }
            }
            Control::Remove {
                device,
                pin,
                new_epoch,
            } => {
                e.array(3)
                    .bytes(&device.0)
                    .uint(*pin)
                    .uint(u64::from(new_epoch.0));
            }
            Control::Pin {
                device,
                pin,
                reason,
            } => {
                e.array(3).bytes(&device.0).uint(*pin).text(reason);
            }
            Control::RoleChange {
                device,
                role,
                allowed_kinds,
                pin,
            } => {
                e.array(4).bytes(&device.0).uint(role_code(*role));
                put_kinds(&mut e, allowed_kinds);
                e.uint(*pin);
            }
            Control::Rotate {
                new_epoch,
                sealed_keys,
                check,
            } => {
                e.array(if check.is_some() { 3 } else { 2 })
                    .uint(u64::from(new_epoch.0));
                put_by_device(&mut e, sealed_keys);
                if let Some(c) = check {
                    e.bytes(c);
                }
            }
            Control::StoreConfig { sealed } => {
                e.array(1).bytes(sealed);
            }
            Control::RecoveryReplace {
                device,
                agreement,
                pin,
            } => {
                e.array(3).bytes(&device.0).bytes(agreement).uint(*pin);
            }
            Control::Carry {
                device,
                sealed_keys,
                checks,
            } => {
                e.array(if checks.is_empty() { 2 } else { 3 })
                    .bytes(&device.0);
                put_by_epoch(&mut e, sealed_keys);
                if !checks.is_empty() {
                    put_checks(&mut e, checks);
                }
            }
        }
        e.finish()
    }

    /// Strictly decode the payload of an entry of `kind`.
    pub fn decode(kind: &str, bytes: &[u8]) -> Result<Control, Error> {
        let mut d = Dec::new(bytes);
        let want = |d: &mut Dec, n: u64| {
            if d.array()? == n {
                Ok(())
            } else {
                Err(Error::BadEncoding("control payload has the wrong shape"))
            }
        };
        let c = match kind {
            KIND_CREATE => {
                want(&mut d, 5)?;
                Control::Create {
                    tag: d.text(MAX_LABEL)?.to_string(),
                    creator_agreement: get_agreement(&mut d)?,
                    recovery: DeviceId(d.bytes_exact::<32>()?),
                    recovery_agreement: get_agreement(&mut d)?,
                    sealed_keys: get_by_device(&mut d)?,
                }
            }
            KIND_ADD => {
                let n = d.array()?;
                if n != 6 && n != 7 {
                    return Err(Error::BadEncoding("control payload has the wrong shape"));
                }
                let device = DeviceId(d.bytes_exact::<32>()?);
                let agreement = get_agreement(&mut d)?;
                let role = role_from(d.uint()?)?;
                let label = d.text(MAX_LABEL)?.to_string();
                let allowed_kinds = get_kinds(&mut d)?;
                let sealed_keys = get_by_epoch(&mut d, MAX_SEALED_LIST)?;
                let checks = if n == 7 {
                    get_checks(&mut d, sealed_keys.len())?
                } else {
                    Vec::new()
                };
                Control::Add {
                    device,
                    agreement,
                    role,
                    label,
                    allowed_kinds,
                    sealed_keys,
                    checks,
                }
            }
            KIND_REMOVE => {
                want(&mut d, 3)?;
                Control::Remove {
                    device: DeviceId(d.bytes_exact::<32>()?),
                    pin: d.uint()?,
                    new_epoch: Epoch(
                        u32::try_from(d.uint()?)
                            .map_err(|_| Error::BadEncoding("epoch too large"))?,
                    ),
                }
            }
            KIND_PIN => {
                want(&mut d, 3)?;
                Control::Pin {
                    device: DeviceId(d.bytes_exact::<32>()?),
                    pin: d.uint()?,
                    reason: d.text(MAX_LABEL * 4)?.to_string(),
                }
            }
            KIND_ROLE => {
                want(&mut d, 4)?;
                Control::RoleChange {
                    device: DeviceId(d.bytes_exact::<32>()?),
                    role: role_from(d.uint()?)?,
                    allowed_kinds: get_kinds(&mut d)?,
                    pin: d.uint()?,
                }
            }
            KIND_ROTATE => {
                let n = d.array()?;
                if n != 2 && n != 3 {
                    return Err(Error::BadEncoding("control payload has the wrong shape"));
                }
                Control::Rotate {
                    new_epoch: Epoch(
                        u32::try_from(d.uint()?)
                            .map_err(|_| Error::BadEncoding("epoch too large"))?,
                    ),
                    sealed_keys: get_by_device(&mut d)?,
                    check: if n == 3 {
                        Some(d.bytes_exact::<32>()?)
                    } else {
                        None
                    },
                }
            }
            KIND_STORE => {
                want(&mut d, 1)?;
                Control::StoreConfig {
                    sealed: d.bytes(MAX_SEALED * 8)?.to_vec(),
                }
            }
            KIND_RECOVERY => {
                want(&mut d, 3)?;
                Control::RecoveryReplace {
                    device: DeviceId(d.bytes_exact::<32>()?),
                    agreement: get_agreement(&mut d)?,
                    pin: d.uint()?,
                }
            }
            KIND_CARRY => {
                let n = d.array()?;
                if n != 2 && n != 3 {
                    return Err(Error::BadEncoding("control payload has the wrong shape"));
                }
                let device = DeviceId(d.bytes_exact::<32>()?);
                let sealed_keys = get_by_epoch(&mut d, MAX_CARRY_KEYS as u64)?;
                let checks = if n == 3 {
                    get_checks(&mut d, sealed_keys.len())?
                } else {
                    Vec::new()
                };
                Control::Carry {
                    device,
                    sealed_keys,
                    checks,
                }
            }
            _ => return Err(Error::BadEncoding("unknown control kind")),
        };
        d.end()?;
        Ok(c)
    }
}

/// How one entry stands under the membership rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Counts: part of the circle's history.
    Valid,
    /// Cannot be judged yet: something it depends on has not arrived (S14).
    Pending(&'static str),
    /// Never counts, on any replica. Kept as evidence, never shown.
    Invalid(&'static str),
}

/// One stretch of a member's life under one role. It covers entries with a
/// seq above `floor` until the next span starts.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Span {
    floor: u64,
    role: Role,
    allowed: Vec<String>,
}

/// A device the control log has admitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub agreement: AgreementPublic,
    pub label: String,
    /// The paper-card member that can admit a new device after loss.
    pub recovery: bool,
    spans: Vec<Span>,
    /// Set once removed. Entries above it never count.
    pub removed_pin: Option<u64>,
}

impl Member {
    /// The role and allowed kinds that judge an entry at `seq`, or None when the
    /// member was removed and `seq` is above the pin.
    fn span_at(&self, seq: u64) -> Option<&Span> {
        if self.removed_pin.is_some_and(|p| seq > p) {
            return None;
        }
        self.spans.iter().rev().find(|s| s.floor < seq)
    }

    /// The role at `seq`, if the member may write at all then.
    pub fn role_at(&self, seq: u64) -> Option<Role> {
        self.span_at(seq).map(|s| s.role)
    }

    /// The kinds the newest role may write. Empty means every kind.
    pub fn current_kinds(&self) -> &[String] {
        self.spans.last().map_or(&[], |s| &s.allowed)
    }

    /// The newest role, ignoring removal.
    pub fn current_role(&self) -> Role {
        self.spans.last().map_or(Role::Reader, |s| s.role)
    }

    pub fn is_removed(&self) -> bool {
        self.removed_pin.is_some()
    }

    fn is_active_admin(&self) -> bool {
        !self.is_removed() && !self.recovery && self.current_role() == Role::Admin
    }
}

/// One valid `epoch.rotate`: the entry, and everyone it sealed its key to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rotation {
    pub id: EntryId,
    pub recipients: BTreeSet<DeviceId>,
    /// The check of the key it sealed, when it named one (ADR-0039).
    pub check: Option<KeyCheck>,
}

/// What the control log says right now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ControlState {
    pub genesis: Option<EntryId>,
    pub tag: Option<String>,
    pub members: BTreeMap<DeviceId, Member>,
    pub epoch: Epoch,
    /// The valid rotations to each epoch, in replay order. An epoch has more than
    /// one when admins rotated before they had heard of each other (ADR-0030).
    pub rotations: BTreeMap<Epoch, Vec<Rotation>>,
    /// Who has been given a key of each epoch, by the genesis, a `member.add` or
    /// a rotation. A device that holds a key can read what is sealed under it.
    pub holders: BTreeMap<Epoch, BTreeSet<DeviceId>>,
    /// The lowest epoch each member was given a key of by the genesis, a
    /// `member.add` or a rotation (not a carry). A member is meant to read every
    /// epoch from here to the current one (ADR-0031). A member with no entry here
    /// was given no key at all.
    pub floor: BTreeMap<DeviceId, Epoch>,
    /// The keys a `member.add` or an `epoch.carry` named to a member, by check.
    /// It tells two keys of one epoch apart (ADR-0039, G-251).
    pub named: BTreeSet<(DeviceId, Epoch, KeyCheck)>,
    /// What every valid `epoch.carry` handed over: the recipient, and for each
    /// key its epoch and check. Folded into `holders` once every rotation has
    /// been judged, so that the order of the clocks cannot decide whether a
    /// carry counts.
    pub carried: Vec<(DeviceId, CarriedKeys)>,
    /// What [`ControlState::gaps`] said before any carry counted: the members
    /// that miss a key the genesis, an add or a rotation did not give them. An
    /// admin that holds those keys leaves them where the member can find them
    /// without reading anyone's chain (ADR-0039, G-250).
    pub uncarried: Vec<(DeviceId, Vec<Epoch>)>,
    /// The verdict on every control entry held.
    pub status: BTreeMap<EntryId, Status>,
    /// Entries some control entry names as its control head and has not got
    /// yet. When one arrives, even a data entry, the verdicts are judged again.
    pub awaited: std::collections::BTreeSet<EntryId>,
}

impl ControlState {
    /// Removed devices that were given a key of the current epoch. While there is
    /// one, new records sealed under that epoch can be read by someone who was
    /// taken out, and an admin writes a rotation that leaves them out (ADR-0030).
    pub fn exposed(&self) -> Vec<DeviceId> {
        let Some(holders) = self.holders.get(&self.epoch) else {
            return Vec::new();
        };
        holders
            .iter()
            .filter(|d| self.members.get(d).is_some_and(Member::is_removed))
            .copied()
            .collect()
    }

    /// Members who are not removed and were given no key of the current epoch: a
    /// device admitted while another admin's key change was in flight. They
    /// cannot read what is written now until a rotation reaches them (ADR-0030).
    pub fn unreached(&self) -> Vec<DeviceId> {
        let holders = self.holders.get(&self.epoch);
        self.members
            .iter()
            .filter(|(d, m)| !m.is_removed() && !holders.is_some_and(|h| h.contains(d)))
            .map(|(d, _)| *d)
            .collect()
    }

    /// Members who were never given any key. Only a rotation can reach them, since
    /// nobody can seal a key to them under a key they hold (ADR-0031).
    pub fn keyless(&self) -> Vec<DeviceId> {
        self.members
            .iter()
            .filter(|(d, m)| !m.is_removed() && !self.floor.contains_key(d))
            .map(|(d, _)| *d)
            .collect()
    }

    /// Was `device` given the key that this rotation made?
    fn has_rotation_key(&self, device: &DeviceId, epoch: Epoch, r: &Rotation) -> bool {
        if r.recipients.contains(device) {
            return true;
        }
        match r.check {
            Some(c) => self.named.contains(&(*device, epoch, c)),
            // A rotation that names no check cannot be told from its siblings.
            None => self.holds_epoch(device, epoch),
        }
    }

    fn holds_epoch(&self, device: &DeviceId, epoch: Epoch) -> bool {
        self.holders.get(&epoch).is_some_and(|h| h.contains(device))
    }

    /// Does `device` miss a key of `epoch`? An epoch has one key, or several
    /// when admins rotated at once, and then each of them is owed (G-251).
    pub fn lacks(&self, device: &DeviceId, epoch: Epoch) -> bool {
        match self.rotations.get(&epoch) {
            Some(list) if !list.is_empty() => list
                .iter()
                .any(|r| !self.has_rotation_key(device, epoch, r)),
            _ => !self.holds_epoch(device, epoch),
        }
    }

    /// Is the key with this check one `device` still has to be given? True only
    /// for a key that a valid rotation made (or, where the epoch's rotations
    /// name no check, any key of an epoch the member holds nothing of), so an
    /// admin never hands over the same key twice.
    pub fn wants_key(&self, device: &DeviceId, epoch: Epoch, check: &KeyCheck) -> bool {
        let named = self.rotations.get(&epoch);
        match named {
            Some(list) if list.iter().any(|r| r.check.is_some()) => {
                list.iter().any(|r| {
                    r.check.as_ref() == Some(check) && !self.has_rotation_key(device, epoch, r)
                }) || (!self.holds_epoch(device, epoch) && list.iter().any(|r| r.check.is_none()))
            }
            _ => !self.holds_epoch(device, epoch),
        }
    }

    /// For each member who is not removed, the epochs between the first one it
    /// was given and the current one that it misses a key of. A member admitted
    /// while another admin changed the key has one: it holds what its admin held,
    /// and cannot read what was written under a key that admin had not heard of
    /// yet. An admin that holds the key hands it over with an `epoch.carry`
    /// (ADR-0031, G-179).
    pub fn gaps(&self) -> Vec<(DeviceId, Vec<Epoch>)> {
        let mut out = Vec::new();
        for (d, m) in &self.members {
            let Some(first) = self.floor.get(d) else {
                continue;
            };
            if m.is_removed() {
                continue;
            }
            let missing: Vec<Epoch> = (first.0..=self.epoch.0)
                .map(Epoch)
                .filter(|e| self.lacks(d, *e))
                .collect();
            if !missing.is_empty() {
                out.push((*d, missing));
            }
        }
        out
    }

    /// True if the circle needs one more rotation: a removed device holds a key of
    /// the current epoch, or a member was given no key at all. A member who only
    /// misses some keys is given them by a carry, which costs one key and not a
    /// key for every member (ADR-0031).
    pub fn needs_rotation(&self) -> bool {
        !self.exposed().is_empty() || !self.keyless().is_empty()
    }

    /// True if some member misses a key an admin may hold.
    pub fn needs_carry(&self) -> bool {
        !self.gaps().is_empty()
    }

    /// True if `device` may write a healing rotation now: an admin that is
    /// neither removed nor the recovery member.
    pub fn is_healer(&self, device: &DeviceId) -> bool {
        self.members
            .get(device)
            .is_some_and(Member::is_active_admin)
    }

    /// Admins that count against the limit of three: not removed, not the
    /// recovery member.
    pub fn active_admins(&self) -> usize {
        self.members
            .values()
            .filter(|m| m.is_active_admin())
            .count()
    }

    /// Judge an entry's header by who wrote it, at which seq, of which kind.
    /// Control entries are judged for authority only. Their effect is in
    /// [`evaluate_control`]. Data entries are judged for the role at their seq.
    pub fn judge(&self, h: &Header) -> Status {
        let Some(m) = self.members.get(&h.author) else {
            return Status::Pending("author has not been added yet");
        };
        let Some(span) = m.span_at(h.seq) else {
            return Status::Invalid("written after the removal pin");
        };
        match h.class {
            EntryClass::Control => {
                if span.role.can_sign_control() {
                    Status::Valid
                } else {
                    Status::Invalid("only an admin writes control entries")
                }
            }
            EntryClass::Data => {
                if span.role.can_write_kind(&span.allowed, &h.kind) || h.kind == KIND_HEARTBEAT {
                    Status::Valid
                } else {
                    Status::Invalid("the role does not allow this kind")
                }
            }
        }
    }

    /// How much an entry counts toward the author's share of storage (G-022).
    /// A replica keeps every entry of a member who may write what it wrote. It
    /// keeps only a bounded amount of the rest.
    pub fn weight(&self, h: &Header) -> Weight {
        let Some(m) = self.members.get(&h.author) else {
            return Weight::Unknown;
        };
        let Some(span) = m.span_at(h.seq) else {
            return Weight::Dead;
        };
        match h.class {
            EntryClass::Control if span.role.can_sign_control() => Weight::Counts,
            EntryClass::Control => Weight::Dead,
            EntryClass::Data if span.role.can_write_kind(&span.allowed, &h.kind) => Weight::Counts,
            EntryClass::Data if h.kind == KIND_HEARTBEAT => Weight::Light,
            EntryClass::Data => Weight::Dead,
        }
    }
}

/// What an entry weighs against its author's allowance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    /// The author may write this. Kept without a limit.
    Counts,
    /// A heartbeat from a role that may write nothing else. Kept up to a limit.
    Light,
    /// The author may not write this (removed, demoted, wrong kind). Kept as
    /// evidence up to a limit.
    Dead,
    /// The author has not been added yet. Kept up to a limit shared by all such
    /// authors.
    Unknown,
}

/// Replay the control entries a log holds, in replay order, and say what they
/// mean. A pure function: the same entries always give the same state.
///
/// The model (ADR-0012) judges everything by the author's seq, never by the
/// `control_head` the author claims, so a late arrival or a backdated head
/// cannot change an outcome:
///
/// * a device is a member once a valid `member.add` (or the genesis) names it;
/// * its role at seq `s` is the newest span whose floor is below `s`;
/// * after removal, entries above the pin never count.
pub fn evaluate_control(log: &Log) -> ControlState {
    let mut st = ControlState::default();
    let ordered = log.replay();
    let control: Vec<_> = ordered
        .into_iter()
        .filter(|e| e.header.class == EntryClass::Control)
        .collect();

    // The genesis first: it is what makes anyone a member.
    for e in &control {
        if e.header.kind != KIND_CREATE {
            continue;
        }
        let verdict = (|| {
            if st.genesis.is_some() {
                return Status::Invalid("a circle has one genesis");
            }
            if e.header.seq != 1 || e.header.control_head.is_some() {
                return Status::Invalid("the genesis is seq 1 with no control head");
            }
            let Some(payload) = log.payload(&e.id) else {
                return Status::Pending("payload is sealed");
            };
            let Ok(Control::Create {
                tag,
                creator_agreement,
                recovery,
                recovery_agreement,
                sealed_keys,
            }) = Control::decode(KIND_CREATE, payload)
            else {
                return Status::Invalid("bad genesis payload");
            };
            if recovery == e.header.author {
                return Status::Invalid("the recovery member is a different device");
            }
            st.genesis = Some(e.id);
            st.tag = Some(tag);
            let first = st.holders.entry(Epoch(0)).or_default();
            first.insert(e.header.author);
            first.insert(recovery);
            first.extend(sealed_keys.iter().map(|(d, _)| *d));
            for d in [e.header.author, recovery] {
                st.floor.insert(d, Epoch(0));
            }
            st.members.insert(
                e.header.author,
                new_member(creator_agreement, "creator", false, Role::Admin, Vec::new()),
            );
            st.members.insert(
                recovery,
                new_member(
                    recovery_agreement,
                    "recovery",
                    true,
                    Role::Admin,
                    Vec::new(),
                ),
            );
            Status::Valid
        })();
        st.status.insert(e.id, verdict);
    }

    // Judge each entry after the control head it names, so a device whose clock
    // runs behind is not judged before the entries that made it a member. Among
    // the entries ready at once, replay order decides.
    //
    // A rotation that skips an epoch is put aside, not refused: the rotation it
    // follows may sort after it when a clock is wrong (ADR-0031, G-201). Aside
    // entries are judged again as soon as the epoch moves. Only when nothing else
    // can move the epoch is the rest judged as it stands.
    let mut waiting: Vec<_> = control
        .iter()
        .filter(|e| e.header.kind != KIND_CREATE)
        .collect();
    let mut done: std::collections::BTreeSet<EntryId> = st.genesis.into_iter().collect();
    let mut aside: std::collections::BTreeSet<EntryId> = std::collections::BTreeSet::new();
    while !waiting.is_empty() {
        let is_ready = |e: &&&Entry| match e.header.control_head {
            None => true,
            Some(head) => {
                done.contains(&head)
                    || log
                        .get(&head)
                        .is_none_or(|h| h.header.class != EntryClass::Control)
            }
        };
        let ready = waiting
            .iter()
            .position(|e| !aside.contains(&e.id) && is_ready(e));
        let (at, force) = match ready {
            Some(at) => (at, false),
            // Everything left is aside or blocked: judge the first aside entry as
            // it stands. A cycle cannot happen (ids are hashes), but never loop
            // forever.
            None => (
                waiting
                    .iter()
                    .position(|e| aside.contains(&e.id))
                    .unwrap_or(0),
                true,
            ),
        };
        let e = waiting.remove(at);
        let h = &e.header;
        let epoch_before = st.epoch;
        let mut put_aside = false;
        let verdict = (|| {
            if st.genesis.is_none() {
                return Status::Pending("the genesis has not arrived");
            }
            let Some(payload) = log.payload(&e.id) else {
                return Status::Pending("payload is sealed");
            };
            if let Some(head) = h.control_head {
                match log.get(&head) {
                    None => {
                        st.awaited.insert(head);
                        return Status::Pending("control head has not arrived");
                    }
                    Some(x) if x.header.class != EntryClass::Control => {
                        return Status::Invalid("control head is not a control entry");
                    }
                    Some(_) => {}
                }
            }
            match st.judge(h) {
                Status::Valid => {}
                other => return other,
            }
            let Ok(c) = Control::decode(&h.kind, payload) else {
                return Status::Invalid("bad control payload");
            };
            if let Control::Rotate { new_epoch, .. } = &c {
                if !force && new_epoch.0 > st.epoch.0.saturating_add(1) {
                    put_aside = true;
                    return Status::Pending("an earlier rotation has not been judged yet");
                }
            }
            apply(&mut st, e.id, c)
        })();
        if put_aside {
            aside.insert(e.id);
            waiting.insert(at, e);
            continue;
        }
        st.status.insert(e.id, verdict);
        done.insert(e.id);
        if st.epoch != epoch_before {
            aside.clear();
        }
    }
    st.uncarried = st.gaps();
    // Keys handed over by a carry count once every rotation is judged. A carry for
    // an epoch that does not exist is valid but gives nothing.
    for (device, keys) in st.carried.clone() {
        for (epoch, check) in keys {
            if epoch <= st.epoch {
                st.holders.entry(epoch).or_default().insert(device);
                if let Some(c) = check {
                    st.named.insert((device, epoch, c));
                }
            }
        }
    }
    st
}

fn new_member(
    agreement: AgreementPublic,
    label: &str,
    recovery: bool,
    role: Role,
    allowed: Vec<String>,
) -> Member {
    Member {
        agreement,
        label: label.to_string(),
        recovery,
        spans: vec![Span {
            floor: 0,
            role,
            allowed,
        }],
        removed_pin: None,
    }
}

fn apply(st: &mut ControlState, id: EntryId, c: Control) -> Status {
    match c {
        Control::Create { .. } => Status::Invalid("a circle has one genesis"),
        Control::Add {
            device,
            agreement,
            role,
            label,
            allowed_kinds,
            sealed_keys,
            checks,
        } => {
            if st.members.contains_key(&device) {
                return Status::Invalid("already a member");
            }
            if role == Role::Admin && st.active_admins() >= MAX_ADMINS {
                return Status::Invalid("at most three admins besides the recovery member");
            }
            st.members.insert(
                device,
                new_member(agreement, &label, false, role, allowed_kinds),
            );
            for ((epoch, _), check) in sealed_keys.iter().zip(&checks) {
                st.named.insert((device, *epoch, *check));
            }
            for (epoch, _) in sealed_keys {
                st.holders.entry(epoch).or_default().insert(device);
                let first = st.floor.entry(device).or_insert(epoch);
                *first = (*first).min(epoch);
            }
            Status::Valid
        }
        Control::Remove { device, pin, .. } => {
            let admins_left = st
                .members
                .iter()
                .filter(|(d, m)| **d != device && m.is_active_admin())
                .count();
            let Some(m) = st.members.get_mut(&device) else {
                return Status::Invalid("not a member");
            };
            if m.recovery {
                return Status::Invalid("the recovery member cannot be removed");
            }
            if m.is_removed() {
                return Status::Invalid("already removed");
            }
            if m.is_active_admin() && admins_left == 0 {
                return Status::Invalid("would leave no admin");
            }
            m.removed_pin = Some(pin);
            Status::Valid
        }
        Control::Pin { device, pin, .. } => {
            let Some(m) = st.members.get_mut(&device) else {
                return Status::Invalid("not a member");
            };
            if let Some(old) = m.removed_pin {
                if pin <= old {
                    return Status::Invalid("a pin only goes up");
                }
                m.removed_pin = Some(pin);
            } else {
                let span = m.spans.last_mut().expect("a member has a span");
                if pin <= span.floor {
                    return Status::Invalid("a pin only goes up");
                }
                // Entries up to the pin keep the earlier role.
                span.floor = pin;
            }
            Status::Valid
        }
        Control::RoleChange {
            device,
            role,
            allowed_kinds,
            pin,
        } => {
            let active_admins = st.active_admins();
            let other_admins = st
                .members
                .iter()
                .filter(|(d, m)| **d != device && m.is_active_admin())
                .count();
            let Some(m) = st.members.get_mut(&device) else {
                return Status::Invalid("not a member");
            };
            if m.recovery {
                return Status::Invalid("the recovery member stays an admin");
            }
            if m.is_removed() {
                return Status::Invalid("already removed");
            }
            let floor = m.spans.last().map_or(0, |s| s.floor);
            if pin < floor {
                return Status::Invalid("a pin only goes up");
            }
            if role == Role::Admin && !m.is_active_admin() && active_admins >= MAX_ADMINS {
                return Status::Invalid("at most three admins besides the recovery member");
            }
            if role != Role::Admin && m.is_active_admin() && other_admins == 0 {
                return Status::Invalid("would leave no admin");
            }
            m.spans.push(Span {
                floor: pin,
                role,
                allowed: allowed_kinds,
            });
            Status::Valid
        }
        Control::Rotate {
            new_epoch,
            sealed_keys,
            check,
        } => {
            // The next epoch, or one that already has a key: admins who remove
            // someone at the same time each write a key for the same epoch, and
            // every one of them is kept (ADR-0030). Epoch 0 is the genesis's.
            if new_epoch.0 == 0 || new_epoch.0 > st.epoch.0 + 1 {
                return Status::Invalid("an epoch rotation goes up by one");
            }
            let list = st.rotations.entry(new_epoch).or_default();
            if list.len() >= MAX_ROTATIONS_PER_EPOCH {
                return Status::Invalid("too many rotations for one epoch");
            }
            let recipients: BTreeSet<DeviceId> = sealed_keys.iter().map(|(d, _)| *d).collect();
            list.push(Rotation {
                id,
                recipients: recipients.clone(),
                check,
            });
            for d in &recipients {
                let first = st.floor.entry(*d).or_insert(new_epoch);
                *first = (*first).min(new_epoch);
            }
            st.holders.entry(new_epoch).or_default().extend(recipients);
            if new_epoch > st.epoch {
                st.epoch = new_epoch;
            }
            Status::Valid
        }
        Control::StoreConfig { .. } => Status::Valid,
        Control::Carry {
            device,
            sealed_keys,
            checks,
        } => {
            if sealed_keys.is_empty() {
                return Status::Invalid("a carry holds at least one key");
            }
            let Some(m) = st.members.get(&device) else {
                return Status::Invalid("not a member");
            };
            if m.is_removed() {
                return Status::Invalid("already removed");
            }
            let keys = sealed_keys
                .iter()
                .enumerate()
                .map(|(i, (e, _))| (*e, checks.get(i).copied()))
                .collect();
            st.carried.push((device, keys));
            Status::Valid
        }
        Control::RecoveryReplace {
            device,
            agreement,
            pin,
        } => {
            if st.members.contains_key(&device) {
                return Status::Invalid("already a member");
            }
            let Some(old) = st
                .members
                .values_mut()
                .find(|m| m.recovery && !m.is_removed())
            else {
                return Status::Invalid("there is no recovery member to replace");
            };
            // What the old words signed up to the pin still counts. Nothing after.
            old.removed_pin = Some(pin);
            st.members.insert(
                device,
                new_member(agreement, "recovery", true, Role::Admin, Vec::new()),
            );
            Status::Valid
        }
    }
}
