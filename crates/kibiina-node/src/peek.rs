//! Look inside a join request without acting on it, so an admin can check who
//! is asking before letting them in. A request holds only public information.

use kibiina_core::error::Error;
use kibiina_core::ids::DeviceId;
use kibiina_crypto::Suite;

use crate::code::JoinRequest;

/// Who a request is from: the device id and the name it gave itself. The name
/// is typed by whoever made the request, so it proves nothing. The device id
/// is what the new device itself shows, and is what to compare.
pub fn request_summary(request_code: &str) -> Result<(DeviceId, String), Error> {
    let req = JoinRequest::from_code(&Suite::default().hasher, request_code)?;
    Ok((req.device, req.label))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_names_its_device_and_label() {
        let r = JoinRequest {
            device: DeviceId([7; 32]),
            agreement: [9; 32],
            label: "farm iPad".into(),
        };
        let code = r.to_code(&Suite::default().hasher);
        let (d, l) = request_summary(&code).unwrap();
        assert_eq!((d, l.as_str()), (DeviceId([7; 32]), "farm iPad"));
        assert!(request_summary("kib1-req-nonsense").is_err());
    }
}
