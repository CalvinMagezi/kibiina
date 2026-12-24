//! Room on the hub (ADR-0045): the quota with its end kept for records, each
//! member device's share, what a refusal says, and the names that are refused
//! because they would block a directory.

use std::io::{self, BufReader};

use kibiina_sync::NoRoom;

use super::{Out, Shared, early, once_a_minute};
use crate::http::{WHY_HEADER, hex};
use crate::share::{self, Kind};
use crate::wire::Wire;

/// Who is asking, as far as shares go.
pub(super) struct Caller {
    /// The device's channel key. `None` on the plain road, which has one key
    /// for everybody.
    pub(super) device: Option<[u8; 32]>,
    /// The device again, when the roster lists it as a member: the ones that
    /// have a share.
    pub(super) member: Option<[u8; 32]>,
}

impl Shared {
    /// The bytes that only records may use.
    pub(super) fn records_room(&self) -> u64 {
        let max = self.cfg.max_bytes;
        self.cfg
            .records_room
            .unwrap_or_else(|| share::RECORDS_ROOM.min(max / 8))
    }

    /// Where uploads of this kind must stop. `None` when the hub has no limit.
    pub(super) fn ceiling(&self, kind: Kind) -> Option<u64> {
        let max = self.cfg.max_bytes;
        (max > 0).then(|| match kind {
            Kind::Records => max,
            Kind::Pictures => max.saturating_sub(self.records_room()),
        })
    }

    /// Why `n` more bytes of `kind` do not fit, when they do not.
    pub(super) fn no_room(&self, used: u64, n: u64, kind: Kind) -> Option<NoRoom> {
        let after = used.saturating_add(n);
        if after <= self.ceiling(kind)? {
            None
        } else if after <= self.cfg.max_bytes {
            Some(NoRoom::KeptForRecords)
        } else {
            Some(NoRoom::Full)
        }
    }

    /// Hold `n` bytes of the quota, or say why not.
    pub(super) fn reserve(&self, n: u64, kind: Kind) -> Result<(), NoRoom> {
        let mut used = self.used.lock().unwrap();
        if let Some(why) = self.no_room(*used, n, kind) {
            return Err(why);
        }
        *used += n;
        Ok(())
    }

    /// Hold `n` bytes of the caller's share for the upload `key`.
    pub(super) fn hold_share(
        &self,
        key: &str,
        what: &str,
        caller: &Caller,
        kind: Kind,
        n: u64,
    ) -> Result<(), NoRoom> {
        let Some(device) = caller.member else {
            return Ok(());
        };
        // A tiny file still takes a place on the disk and a line in every
        // listing, so it counts for more than its bytes (G-596).
        let n = n.max(share::MIN_COUNTED);
        let limit = self.cfg.shares.limit(&device, kind);
        if limit == 0
            || self
                .ledger
                .hold(key, what, &device, kind, n, limit, share::today())
        {
            return Ok(());
        }
        Err(NoRoom::Share)
    }

    pub(super) fn share_done(&self, key: &str) {
        if let Err(e) = self.ledger.done(key, share::today()) {
            self.log(&format!(
                "could not save the count of what each device has used: {e}"
            ));
        }
    }

    /// Answer 507 and say why, once a minute in the log for each device.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn refuse(
        &self,
        r: &mut BufReader<Wire>,
        out: &mut Out,
        why: NoRoom,
        caller: &Caller,
        kind: Kind,
        body_len: u64,
    ) -> io::Result<bool> {
        let device = caller.device.unwrap_or_default();
        if once_a_minute(&self.refusals, (device, kind)) {
            let who = match caller.device {
                Some(d) => format!("device {}", hex(&d[..6])),
                None => "a device on the old road".into(),
            };
            let what = kind.word();
            self.log(&match why {
                NoRoom::Share => format!(
                    "{who} has used its share of {what} for these {} days and was turned away. It keeps them and tries again later. `--no-share` gives a device no limit",
                    share::SHARE_DAYS
                ),
                NoRoom::KeptForRecords => format!(
                    "{who}: {what} were turned away, because the room left is kept for records. Raise --max-bytes, or move the hub to a larger disk"
                ),
                NoRoom::Full => format!("{who}: the hub is full. Raise --max-bytes"),
            });
        }
        let extra: &[(&str, String)] = match why {
            NoRoom::Share => &[(WHY_HEADER, "share".into())],
            NoRoom::KeptForRecords => &[(WHY_HEADER, "records-only".into())],
            NoRoom::Full => &[],
        };
        early(r, out, 507, extra, &why.to_string(), body_len, self)
    }
}

/// A file with one of these names would stand where a directory has to be, and
/// since nothing is ever overwritten or deleted, every later upload under it
/// would fail for good. Circle, author and recovery tags are 16 hex digits, and
/// no file a device sends is named like one (G-475).
pub(super) fn takes_a_directory(name: &str) -> bool {
    let tag = |s: &str| s.len() == 16 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    let mut segments = name.rsplit('/');
    let last = segments.next().unwrap_or_default();
    name == "blobs" || (segments.count() <= 1 && tag(last))
}
