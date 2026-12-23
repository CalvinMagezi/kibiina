//! Look inside a join request or an invite without acting on it, so people can
//! compare numbers first. Neither holds a secret anyone else can open.

use kibiina_core::error::Error;
use kibiina_core::ids::DeviceId;
use kibiina_crypto::Suite;

use crate::code::{Invite, JoinRequest};

/// What a request says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestSummary {
    pub device: DeviceId,
    /// Typed by whoever made the request, so it proves nothing.
    pub label: String,
    /// What the new device itself shows, and what to compare.
    pub check_number: String,
}

/// Who a request is from, read without acting on it.
pub fn request_summary(request_code: &str) -> Result<RequestSummary, Error> {
    let hasher = Suite::default().hasher;
    let req = JoinRequest::from_code(&hasher, request_code)?;
    Ok(RequestSummary {
        check_number: req.check_number(&hasher),
        device: req.device,
        label: req.label,
    })
}

/// The number of an invite, the same on the admin's screen and the new device's.
pub fn invite_check_number(invite_code: &str) -> Result<String, Error> {
    let hasher = Suite::default().hasher;
    Ok(Invite::from_code(&hasher, invite_code)?.check_number(&hasher))
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::Profile;

    #[test]
    fn a_request_names_its_device_and_label() {
        let dir = std::env::temp_dir().join(format!("kibiina-peek-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = Profile::open(&dir, "farm iPad").unwrap();
        let s = request_summary(&p.join_request_code()).unwrap();
        assert_eq!((s.device, s.label.as_str()), (p.device_id(), "farm iPad"));
        assert_eq!(s.check_number, p.join_check_number());
        assert!(request_summary("kib1-req-nonsense").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
