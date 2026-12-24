//! Who is in the circle, what each may do, and leaving it.

use std::collections::{BTreeMap, BTreeSet};

use kibiina_core::entry::EntryClass;
use kibiina_core::error::Error;
use kibiina_core::ids::{DeviceId, Epoch};
use kibiina_core::membership::{Control, Status};
use kibiina_core::role::Role;

use crate::profile::Profile;

/// The record by which the founder says what their device is called. The
/// genesis entry carries no name (spec 02), so without it every other device
/// reads "creator" (G-842).
pub(crate) const KIND_NAME: &str = "kibiina.name";
/// Where a device lives, shared so that every device judges the circle's safety
/// from the same places (G-537). The device's id, a line end, then the place.
pub(crate) const KIND_PLACE: &str = "kibiina.place";
/// The members this device has already heard of, ids end to end. Noted on this
/// device only.
const HEARD_OF: &str = "heard_of_members";

/// Devices that joined or left the circle since this device last said so.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Comings {
    pub joined: Vec<(DeviceId, String)>,
    pub left: Vec<(DeviceId, String)>,
}

/// What the core calls the founder.
const FOUNDER: &str = "creator";
/// The longest name taken from the log, in bytes.
const MAX_NAME: usize = 128;

/// One member of the circle, without the recovery member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub device: DeviceId,
    pub name: String,
    pub role: Role,
    pub me: bool,
    pub removed: bool,
    pub place: Option<String>,
    pub last_seen_ms: Option<u64>,
}

impl Profile {
    /// Say this device's name in the log, when the log has none for it.
    pub fn announce_name(&mut self) -> Result<(), Error> {
        let me = self.device_id();
        let c = self.need_circle()?;
        if c.state()
            .members
            .get(&me)
            .is_none_or(|m| m.label != FOUNDER)
        {
            return Ok(());
        }
        let name = self.label.clone();
        self.write_entry(EntryClass::Data, KIND_NAME, name.as_bytes())?;
        Ok(())
    }

    /// What each device has said it is called, the latest word standing. A
    /// device names only itself.
    fn said_names(&self) -> BTreeMap<DeviceId, String> {
        let mut said = BTreeMap::new();
        let Ok(c) = self.need_circle() else {
            return said;
        };
        for e in c.valid_replay() {
            if e.header.class != EntryClass::Data || e.header.kind != KIND_NAME {
                continue;
            }
            let name = c
                .log()
                .payload(&e.id)
                .and_then(|p| std::str::from_utf8(p).ok());
            if let Some(name) = name.map(str::trim)
                && !name.is_empty()
                && name.len() <= MAX_NAME
                && !name.chars().any(char::is_control)
            {
                said.insert(e.header.author, name.to_string());
            }
        }
        said
    }

    /// Where each device lives, as far as this device knows: what an admin or
    /// the device itself said in the circle, the latest standing, and over it
    /// what was noted here.
    pub(crate) fn places(&self) -> Result<BTreeMap<DeviceId, String>, Error> {
        let c = self.need_circle()?;
        let state = c.state();
        let mut places = BTreeMap::new();
        for e in c.valid_replay() {
            if e.header.class != EntryClass::Data || e.header.kind != KIND_PLACE {
                continue;
            }
            let said = c
                .log()
                .payload(&e.id)
                .and_then(|p| std::str::from_utf8(p).ok());
            let Some((who, place)) = said.and_then(|s| s.split_once('\n')) else {
                continue;
            };
            let Ok(who) = kibiina_core::hex::decode_array::<32>(who).map(DeviceId) else {
                continue;
            };
            let may_say = who == e.header.author
                || state
                    .members
                    .get(&e.header.author)
                    .is_some_and(|m| !m.is_removed() && m.current_role() == Role::Admin);
            let fits = !place.trim().is_empty()
                && place.len() <= MAX_NAME * 2
                && !place.chars().any(char::is_control);
            if may_say && fits {
                places.insert(who, place.trim().to_string());
            }
        }
        for d in state.members.keys() {
            if let Some(p) = self.store.kv_get(&format!("place/{}", d.to_hex()))? {
                places.insert(*d, String::from_utf8_lossy(&p).into_owned());
            }
        }
        Ok(places)
    }

    /// The devices in the circle now, but for the paper card.
    fn present(&self) -> Result<BTreeSet<DeviceId>, Error> {
        Ok(self
            .need_circle()?
            .state()
            .members
            .iter()
            .filter(|(_, m)| !m.recovery && !m.is_removed())
            .map(|(d, _)| *d)
            .collect())
    }

    fn heard_of(&self) -> Result<Option<BTreeSet<DeviceId>>, Error> {
        Ok(self.store.kv_get(HEARD_OF)?.map(|v| {
            v.chunks_exact(32)
                .filter_map(|c| c.try_into().ok().map(DeviceId))
                .collect()
        }))
    }

    fn hear(&mut self, members: &BTreeSet<DeviceId>) -> Result<(), Error> {
        let bytes: Vec<u8> = members.iter().flat_map(|d| d.0).collect();
        Ok(self.store.kv_set(HEARD_OF, &bytes)?)
    }

    /// What this device did itself is no news to it. Before the first look
    /// there is nothing to amend.
    pub(crate) fn expect_member(&mut self, device: DeviceId, there: bool) -> Result<(), Error> {
        if let Some(mut heard) = self.heard_of()? {
            if there {
                heard.insert(device);
            } else {
                heard.remove(&device);
            }
            self.hear(&heard)?;
        }
        Ok(())
    }

    /// Who joined or left since the last call, each said once. The first call
    /// says nothing: a new device hears of the circle as it is (G-850).
    pub fn comings(&mut self) -> Result<Comings, Error> {
        let now = self.present()?;
        let me = self.device_id();
        // Nothing to compare with until a look that already held this device:
        // a device that just joined has not received the circle yet.
        let Some(before) = self.heard_of()?.filter(|b| b.contains(&me)) else {
            self.hear(&now)?;
            return Ok(Comings::default());
        };
        if before == now {
            return Ok(Comings::default());
        }
        let names = self.names()?;
        let named = |d: &DeviceId| (*d, names.get(d).cloned().unwrap_or_default());
        let out = Comings {
            joined: now
                .difference(&before)
                .filter(|d| **d != me)
                .map(named)
                .collect(),
            left: before
                .difference(&now)
                .filter(|d| **d != me)
                .map(named)
                .collect(),
        };
        self.hear(&now)?;
        Ok(out)
    }

    /// The name to show for a member: this device's own, else the log's. Where
    /// the log has only the core's word for the founder, what the founder said.
    fn name_of(
        &self,
        device: &DeviceId,
        logged: &str,
        said: &BTreeMap<DeviceId, String>,
    ) -> String {
        if *device == self.device_id() {
            self.label.clone()
        } else if logged == FOUNDER {
            said.get(device).map_or(logged, String::as_str).to_string()
        } else {
            logged.to_string()
        }
    }

    /// The names of every member, by device.
    pub fn names(&self) -> Result<BTreeMap<DeviceId, String>, Error> {
        let c = self.need_circle()?;
        let said = self.said_names();
        Ok(c.state()
            .members
            .iter()
            .map(|(d, m)| (*d, self.name_of(d, &m.label, &said)))
            .collect())
    }

    /// Everyone who was ever added, this device first, then by name.
    pub fn people(&self) -> Result<Vec<Person>, Error> {
        let c = self.need_circle()?;
        let me = self.device_id();
        let seen: BTreeMap<DeviceId, u64> = self
            .status()?
            .rows
            .into_iter()
            .filter_map(|r| Some((r.device, r.last_seen_ms?)))
            .collect();
        let said = self.said_names();
        let places = self.places()?;
        let mut out = Vec::new();
        for (d, m) in &c.state().members {
            if m.recovery {
                continue;
            }
            out.push(Person {
                device: *d,
                name: self.name_of(d, &m.label, &said),
                role: m.current_role(),
                me: *d == me,
                removed: m.is_removed(),
                place: places.get(d).cloned(),
                last_seen_ms: seen.get(d).copied(),
            });
        }
        out.sort_by(|a, b| b.me.cmp(&a.me).then_with(|| a.name.cmp(&b.name)));
        Ok(out)
    }

    /// Change what a device may do, keeping the kinds it was limited to.
    pub fn set_role(&mut self, device: &DeviceId, role: Role) -> Result<(), Error> {
        let c = self.need_circle()?;
        let m = c
            .state()
            .members
            .get(device)
            .filter(|m| !m.recovery && !m.is_removed())
            .ok_or(Error::Refused("no such member"))?;
        let allowed_kinds = m.current_kinds().to_vec();
        // Entries up to the pin keep the old role. For this device the pin
        // covers the entry that makes the change.
        let mut pin = c.log().head_seq(device);
        if *device == self.device_id() {
            pin += 1;
        }
        self.control(Control::RoleChange {
            device: *device,
            role,
            allowed_kinds,
            pin,
        })
    }

    /// Take this device out of the circle, when the circle would still have an
    /// admin without it. `false` means it stays listed, because this device may
    /// not remove anyone, or is the only admin. An admin's next sync then makes
    /// a new key (ADR-0030).
    pub fn remove_self(&mut self) -> Result<bool, Error> {
        let me = self.device_id();
        let c = self.need_circle()?;
        let st = c.state();
        let is_admin = st
            .members
            .get(&me)
            .is_some_and(|m| !m.is_removed() && m.current_role() == Role::Admin);
        let other_admin = st.members.iter().any(|(d, m)| {
            *d != me && !m.recovery && !m.is_removed() && m.current_role() == Role::Admin
        });
        if !is_admin || !other_admin {
            return Ok(false);
        }
        let pin = c.log().head_seq(&me) + 1;
        let new_epoch = Epoch(st.epoch.0 + 1);
        self.control(Control::Remove {
            device: me,
            pin,
            new_epoch,
        })?;
        Ok(true)
    }

    /// Write a control entry and fail if the circle judges it not allowed.
    /// Whether a record of this kind, written now, would count. False for a
    /// reader, a removed device, a kind this device was not let write, and a
    /// home with no circle (G-504). A device that joined and has not synced yet
    /// does not know what it was let do, so it may write: offline must work.
    pub fn may_write(&self, kind: &str) -> bool {
        let me = self.device_id();
        self.circle()
            .is_some_and(|c| match c.state().members.get(&me) {
                Some(m) => {
                    !m.is_removed() && m.current_role().can_write_kind(m.current_kinds(), kind)
                }
                None => true,
            })
    }

    /// Whether this device is an admin of its circle.
    pub fn is_admin(&self) -> bool {
        let me = self.device_id();
        self.circle()
            .and_then(|c| c.state().members.get(&me))
            .is_some_and(|m| !m.is_removed() && m.current_role() == Role::Admin)
    }

    fn control(&mut self, c: Control) -> Result<(), Error> {
        let e = self.write_entry(EntryClass::Control, c.kind(), &c.encode())?;
        match self.need_circle()?.status(&e.id) {
            Some(Status::Valid) => Ok(()),
            Some(Status::Invalid(why)) => Err(Error::Refused(why)),
            _ => Err(Error::Refused("this device may not change that")),
        }
    }
}
