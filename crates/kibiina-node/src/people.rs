//! Who is in the circle, what each may do, and leaving it.

use std::collections::BTreeMap;

use kibiina_core::entry::EntryClass;
use kibiina_core::error::Error;
use kibiina_core::ids::{DeviceId, Epoch};
use kibiina_core::membership::{Control, Status};
use kibiina_core::role::Role;

use crate::profile::Profile;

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
    /// The name to show for a member. The founder's name is not in the log
    /// (G-842), so this device shows its own, and others see the log's.
    fn name_of(&self, device: &DeviceId, logged: &str) -> String {
        if *device == self.device_id() {
            self.label.clone()
        } else {
            logged.to_string()
        }
    }

    /// The names of every member, by device.
    pub fn names(&self) -> Result<BTreeMap<DeviceId, String>, Error> {
        let c = self.need_circle()?;
        Ok(c.state()
            .members
            .iter()
            .map(|(d, m)| (*d, self.name_of(d, &m.label)))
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
        let mut out = Vec::new();
        for (d, m) in &c.state().members {
            if m.recovery {
                continue;
            }
            out.push(Person {
                device: *d,
                name: self.name_of(d, &m.label),
                role: m.current_role(),
                me: *d == me,
                removed: m.is_removed(),
                place: self
                    .store
                    .kv_get(&format!("place/{}", d.to_hex()))?
                    .map(|p| String::from_utf8_lossy(&p).into_owned()),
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
