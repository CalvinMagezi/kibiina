//! What an admin device may change on the hub: the roster of devices
//! (ADR-0023) and the link secret (ADR-0043). See `docs/HUB.md`.

use std::io::{self, BufReader};

use kibiina_crypto::hybrid;

use super::{Out, Shared};
use crate::auth::Covered;
use crate::http::read_body;
use crate::roster::{self, Level, RosterError};
use crate::secrets::SecretsError;
use crate::wire::Wire;

/// A sealed link secret is about 1.2 KB.
const MAX_SEALED_SECRET: u64 = 2048;

/// `GET /?roster`: an admin reads the roster.
pub(super) fn roster_get(sh: &Shared, out: &mut Out, level: Option<Level>) -> io::Result<bool> {
    let (Some(Level::Admin), Some(sc)) = (level, sh.cfg.secure.as_ref()) else {
        out.text(403, "only an admin device can read the roster", true)?;
        return Ok(false);
    };
    out.send(
        200,
        &[("content-type", "text/plain".into())],
        sc.roster.text().as_bytes(),
        false,
    )?;
    Ok(true)
}

/// `PUT /?roster=<version>`: an admin replaces the roster (docs/HUB.md).
pub(super) fn roster_put(
    sh: &Shared,
    r: &mut BufReader<Wire>,
    out: &mut Out,
    who: Option<&[u8; 32]>,
    level: Option<Level>,
    cov: &Covered,
    version: &str,
) -> io::Result<bool> {
    let (Some(who), Some(Level::Admin), Some(sc)) = (who, level, sh.cfg.secure.as_ref()) else {
        out.text(403, "only an admin device can change the roster", true)?;
        return Ok(false);
    };
    let (Ok(version), Some(len)) = (version.parse::<u64>(), cov.content_length) else {
        out.text(400, "send a version and a Content-Length", true)?;
        return Ok(false);
    };
    if len > roster::MAX_BODY {
        out.text(413, "too big", true)?;
        return Ok(false);
    }
    let mut body = Vec::with_capacity(len as usize);
    read_body(r, len, sh.cfg.read_timeout, sh.cfg.read_timeout * 4, |c| {
        body.extend_from_slice(c);
        Ok(())
    })?;
    let devices = std::str::from_utf8(&body)
        .map_err(|_| RosterError::Bad("not text"))
        .and_then(roster::parse_devices);
    let result = devices.and_then(|d| sc.roster.replace(Some(who), version, d));
    match result {
        Ok(()) => {
            sh.log(&format!(
                "the roster is now version {version} ({} devices)",
                sc.roster.len()
            ));
            out.send(
                200,
                &[("x-kibiina-roster-version", version.to_string())],
                b"",
                false,
            )?;
            Ok(true)
        }
        Err(RosterError::Stale { held }) => {
            out.send(
                409,
                &[("x-kibiina-roster-version", held.to_string())],
                b"a roster this new or newer is already held",
                false,
            )?;
            Ok(true)
        }
        Err(RosterError::Refused(why)) => {
            out.text(403, why, false)?;
            Ok(true)
        }
        Err(RosterError::Bad(why)) => {
            out.text(400, why, false)?;
            Ok(true)
        }
    }
}

/// `GET /?secret-key`: the key an admin seals a new link secret to.
pub(super) fn secret_key(sh: &Shared, out: &mut Out, level: Option<Level>) -> io::Result<bool> {
    let (Some(Level::Admin), Some(sc)) = (level, sh.cfg.secure.as_ref()) else {
        out.text(403, "only an admin device can change the secret", true)?;
        return Ok(false);
    };
    out.send(
        200,
        &[("content-type", "application/octet-stream".into())],
        &hybrid::public_from_secret(&sc.box_secret),
        false,
    )?;
    Ok(true)
}

/// `PUT /?secret`: an admin gives the hub a new link secret, sealed with
/// X-Wing to the key above. The channel alone would hand it to whoever recorded
/// it and knows the old secret (ADR-0043).
pub(super) fn secret_put(
    sh: &Shared,
    r: &mut BufReader<Wire>,
    out: &mut Out,
    level: Option<Level>,
    cov: &Covered,
) -> io::Result<bool> {
    let (Some(Level::Admin), Some(sc)) = (level, sh.cfg.secure.as_ref()) else {
        out.text(403, "only an admin device can change the secret", true)?;
        return Ok(false);
    };
    let Some(len) = cov.content_length else {
        out.text(400, "send a Content-Length", true)?;
        return Ok(false);
    };
    if len > MAX_SEALED_SECRET {
        out.text(413, "too big", true)?;
        return Ok(false);
    }
    let mut body = Vec::with_capacity(len as usize);
    read_body(r, len, sh.cfg.read_timeout, sh.cfg.read_timeout * 4, |c| {
        body.extend_from_slice(c);
        Ok(())
    })?;
    let Some((removals, secret)) =
        hybrid::open_sealed(&sc.box_secret, &body).and_then(|p| crate::client::parse_secret(&p))
    else {
        out.text(400, "that is not a secret for this hub", false)?;
        return Ok(true);
    };
    match sc.secrets.add(removals, secret) {
        Ok(new) => {
            if new {
                sh.log(
                    "the hub's secret changed. Devices move to it by themselves; a new device needs the new line",
                );
            }
            out.send(200, &[], b"", false)?;
        }
        Err(SecretsError::Stale { .. }) => {
            out.send(409, &[], b"a newer secret is already held", false)?;
        }
        Err(SecretsError::Save) => {
            out.text(403, "the hub could not save the secret", false)?;
        }
    }
    Ok(true)
}
