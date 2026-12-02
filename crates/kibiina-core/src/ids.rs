//! Identifiers. All are 32 bytes, printed as lowercase hex.

use core::fmt;

use crate::error::Error;
use crate::hex;

macro_rules! id32 {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub [u8; 32]);

        impl $name {
            /// Full lowercase hex.
            pub fn to_hex(&self) -> String {
                hex::encode(&self.0)
            }

            /// Parse full lowercase hex.
            pub fn from_hex(s: &str) -> Result<Self, Error> {
                Ok(Self(hex::decode_array::<32>(s)?))
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({})", stringify!($name), &self.to_hex()[..8])
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.to_hex())
            }
        }
    };
}

id32!(
    /// Hash of a circle's genesis entry. Names the circle everywhere.
    CircleId
);
id32!(
    /// A device's public signing key. One device, one key, never shared.
    DeviceId
);
id32!(
    /// Hash that names one entry. Derived, never chosen.
    EntryId
);

/// Key generation counter. Rotates when a member is removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Epoch(pub u32);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip_and_debug_is_short() {
        let id = DeviceId([7u8; 32]);
        assert_eq!(DeviceId::from_hex(&id.to_hex()).unwrap(), id);
        assert_eq!(format!("{id:?}"), "DeviceId(07070707)");
        assert_eq!(id.to_string().len(), 64);
    }

    #[test]
    fn ordering_is_bytewise() {
        assert!(EntryId([1u8; 32]) < EntryId([2u8; 32]));
    }
}
