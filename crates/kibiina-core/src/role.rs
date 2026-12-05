//! Roles. See `spec/02-circle-and-membership.md`.

/// The reserved kind of the heartbeat: an empty note a device writes after a
/// quiet day, so the others can tell a quiet device from a lost one. Every
/// member may write it, whatever the role, so a reader's copy can be counted
/// (G-031, ADR-0022). The replica keeps only a few thousand per author.
pub const KIND_HEARTBEAT: &str = "kibiina.heartbeat";

/// What a member may do. Every role can read, because every member holds the
/// circle key. A read-only view for outsiders is a different mechanism
/// (an export or a separate view circle), not a role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    /// Signs control entries (add, remove, rotate) and data.
    Admin,
    /// Signs data entries of any kind.
    Writer,
    /// Signs data entries of the kinds an admin allowed, nothing else.
    /// Used for a field worker's reports and a relative adding old records.
    Contributor,
    /// Holds the key, writes nothing.
    Reader,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Admin => "admin",
            Role::Writer => "writer",
            Role::Contributor => "contributor",
            Role::Reader => "reader",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "admin" => Some(Role::Admin),
            "writer" => Some(Role::Writer),
            "contributor" => Some(Role::Contributor),
            "reader" => Some(Role::Reader),
            _ => None,
        }
    }

    pub fn can_sign_control(self) -> bool {
        matches!(self, Role::Admin)
    }

    /// May this role sign a data entry of `kind`, given the kinds the admin
    /// allowed for contributors?
    pub fn can_write_kind(self, allowed_kinds: &[String], kind: &str) -> bool {
        match self {
            Role::Admin | Role::Writer => true,
            Role::Contributor => allowed_kinds.iter().any(|k| k == kind),
            Role::Reader => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrix() {
        let allowed = vec!["farm.milk_sale".to_string()];
        assert!(Role::Admin.can_sign_control());
        assert!(!Role::Writer.can_sign_control());
        assert!(Role::Writer.can_write_kind(&allowed, "anything"));
        assert!(Role::Contributor.can_write_kind(&allowed, "farm.milk_sale"));
        assert!(!Role::Contributor.can_write_kind(&allowed, "farm.expense"));
        assert!(!Role::Reader.can_write_kind(&allowed, "farm.milk_sale"));
    }

    #[test]
    fn names_round_trip() {
        for r in [Role::Admin, Role::Writer, Role::Contributor, Role::Reader] {
            assert_eq!(Role::parse(r.as_str()), Some(r));
        }
        assert_eq!(Role::parse("owner"), None);
    }
}
