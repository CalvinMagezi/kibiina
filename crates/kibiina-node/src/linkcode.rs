//! The hub's line as a code only one device can open (ADR-0072).
//!
//! The line carries the hub's secret. A program that lets a device in for its
//! owner would otherwise hold it in plain text, in its memory, its logs or the
//! list of running commands. Sealed to the key in the device's own request,
//! it passes through all of those as noise.

use kibiina_core::crypto::KeyAgreement;
use kibiina_core::error::Error;
use kibiina_crypto::{OsEntropy, Suite};

use crate::code::{JoinRequest, unwrap_code, wrap};
use crate::profile::Profile;

/// How such a code starts, so a command can tell it from a plain line.
pub const PREFIX: &str = "kib1-link-";

/// `line`, sealed to the device that made `request_code`.
pub fn seal_line(request_code: &str, line: &str) -> Result<String, Error> {
    let suite = Suite::default();
    let req = JoinRequest::from_code(&suite.hasher, request_code)?;
    let sealed = suite
        .boxes
        .seal_to(&req.agreement, line.as_bytes(), &OsEntropy)
        .ok_or(Error::BadEncoding("that device's key cannot be sealed to"))?;
    Ok(wrap(&suite.hasher, "link", sealed))
}

impl Profile {
    /// The line inside a code made by [`seal_line`] for this device.
    pub fn open_line(&self, code: &str) -> Result<String, Error> {
        let suite = Suite::default();
        let sealed = unwrap_code(&suite.hasher, "link", code)?;
        suite
            .boxes
            .open_sealed(&self.device.secret, &sealed)
            .and_then(|b| String::from_utf8(b).ok())
            .ok_or(Error::Refused("that hub code was made for another device"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_device_that_asked_can_read_the_hubs_line() {
        let dir = std::env::temp_dir().join(format!("kibiina-linkcode-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let new = Profile::open(&dir.join("new"), "new").unwrap();
        let other = Profile::open(&dir.join("other"), "other").unwrap();
        let line = "http://hub.example.com:8787/placeholder-line";

        let code = seal_line(&new.join_request_code(), line).unwrap();
        assert!(code.starts_with(PREFIX));
        assert!(!code.contains("example.com") && !code.contains("placeholder"));
        assert_eq!(new.open_line(&code).unwrap(), line);
        assert!(other.open_line(&code).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
