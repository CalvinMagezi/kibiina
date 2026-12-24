//! An invite for a device that is a member already: the pairing was cut after
//! the log let it in and before the keys reached it (ADR-0053). Nothing new is
//! written to the log.

use kibiina_core::error::Error;
use kibiina_core::ids::Epoch;
use kibiina_crypto::Suite;

use crate::code::{Invite, JoinRequest};
use crate::profile::Profile;

impl Profile {
    /// The invite again, or `None` when the request's device is not a member
    /// here with that very key, so that it goes the usual way.
    pub fn invite_again(&mut self, request_code: &str) -> Result<Option<String>, Error> {
        let suite = Suite::default();
        let req = JoinRequest::from_code(&suite.hasher, request_code)?;
        let c = self.need_circle()?;
        let member = c.state().members.get(&req.device);
        if !member.is_some_and(|m| !m.is_removed() && m.agreement == req.agreement) {
            return Ok(None);
        }
        if !self.is_admin() {
            return Err(Error::NotPermitted);
        }
        let (circle, tag) = (c.id(), c.state().tag.clone().unwrap_or_default());
        let held: Vec<(Epoch, [u8; 32])> = self.keys.iter().map(|(e, k)| (*e, *k)).collect();
        let (sealed_keys, _) = self.seal_keys(&req.agreement, &held)?;
        Ok(Some(
            Invite {
                circle,
                tag,
                sealed_keys,
            }
            .to_code(&suite.hasher),
        ))
    }
}
