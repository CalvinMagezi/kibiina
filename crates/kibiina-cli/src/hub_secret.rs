//! How this device keeps up with the hub's secret (ADR-0043).
//!
//! `hub-link.token` holds the newest one this device knows: from the link line,
//! or from the circle after a removal. `hub-link.older` holds a few it had
//! before, for a hub that has not heard the news. They are thrown away as soon
//! as the hub answers to the newest, so nobody on the road can push this device
//! back to an old one for long.

use std::path::Path;

use kibiina_core::hex;
use kibiina_net::{HttpStore, HubUrl, Link, Retry, SecretSent, Secrets};
use kibiina_node::Profile;

use crate::hub::{read_secret, write_secret};

const TOKEN: &str = "hub-link.token";
const OLDER: &str = "hub-link.older";
/// The circle's record this device has already taken, so that a line pasted
/// later is not overruled by it.
const TAKEN: &str = "hub-link.applied";
const SENT: &str = "hub-secret.sent";
/// The secret of the line a person pasted last.
const LINE: &str = "hub-link.line";
/// The record a hub that is a member has already taken.
const HUB_TAKEN: &str = "hub.secret-applied";
/// How many earlier secrets a device keeps. Each one the hub does not know
/// costs a short wait, so only a few.
const MAX_OLDER: usize = 3;

/// The secret this device would link with now.
pub fn newest(home: &Path) -> Option<String> {
    std::env::var("KIBIINA_HUB_TOKEN")
        .ok()
        .filter(|t| !t.is_empty())
        .or_else(|| read_secret(&home.join(TOKEN)))
}

fn older(home: &Path) -> Vec<String> {
    read_secret(&home.join(OLDER))
        .map(|t| t.split_whitespace().map(str::to_string).collect())
        .unwrap_or_default()
}

/// What the secure road to the hub needs, for the device whose key is given.
pub fn link_for(
    home: &Path,
    device_secret: [u8; 32],
    hub_public: [u8; 32],
) -> Result<Link, String> {
    let token = newest(home).ok_or("this device has a hub but no secret for it. Run `kibiina link` again with the whole line the hub printed")?;
    let psk = hex::decode_array::<32>(&token).map_err(|_| {
        "the saved hub secret is not a secure-road secret. Run `kibiina link` again with the khub:// line"
    })?;
    let older = older(home)
        .iter()
        .filter_map(|t| hex::decode_array::<32>(t).ok())
        .collect();
    Ok(Link {
        device_secret,
        hub_public,
        psk,
        older,
    })
}

/// The hub answered to `secret`: if that is still the newest, the earlier ones
/// are of no more use.
pub fn answered(home: &Path, secret: &[u8; 32]) {
    if read_secret(&home.join(TOKEN)).as_deref() == Some(hex::encode(secret).as_str()) {
        let _ = std::fs::remove_file(home.join(OLDER));
    }
}

/// A person pasted a line. `same_hub` says it is the hub we were linked to
/// already.
pub fn pasted(p: &mut Profile, home: &Path, line: &str, same_hub: bool) -> Result<(), String> {
    // The line this device was last given, or the secret it holds, changes
    // nothing: a script may pass `--hub` with the same line every time, long
    // after the device has moved on from the secret in it.
    let known = |file: &str| read_secret(&home.join(file)).as_deref() == Some(line);
    if same_hub && (known(LINE) || known(TOKEN)) {
        return write_secret(&home.join(LINE), line);
    }
    write_secret(&home.join(LINE), line)?;
    write_secret(&home.join(TOKEN), line)?;
    let _ = std::fs::remove_file(home.join(OLDER));
    let _ = std::fs::remove_file(home.join(SENT));
    if let Some(s) = p.hub_secret() {
        write_secret(&home.join(TAKEN), &hex::encode(&s.entry.0))?;
        // The line and the circle disagree: the hub's secrets were thrown away
        // at the hub. An admin draws a new one so that they agree again.
        if hex::encode(&s.secret) != line && p.may_write_hub_secret() {
            p.ask_new_hub_secret()
                .map_err(|e| crate::friendly::plain(&e))?;
        }
    }
    Ok(())
}

/// Take the secret the circle holds, if there is one this device has not seen.
pub fn follow(p: &Profile, home: &Path) -> Option<String> {
    let secure = p
        .hub()
        .is_some_and(|a| HubUrl::parse(a).is_ok_and(|u| u.hub_public.is_some()));
    if !secure || std::env::var_os("KIBIINA_HUB_TOKEN").is_some_and(|v| !v.is_empty()) {
        return None;
    }
    let record = p.hub_secret()?;
    let entry = hex::encode(&record.entry.0);
    if read_secret(&home.join(TAKEN)).as_deref() == Some(entry.as_str()) {
        return None;
    }
    let token = read_secret(&home.join(TOKEN))?;
    let next = hex::encode(&record.secret);
    let mut changed = false;
    if token != next {
        let mut before = older(home);
        before.retain(|t| *t != next && *t != token);
        before.insert(0, token);
        // Drop from the middle: the last one is the one the hub is known to
        // have answered to.
        while before.len() > MAX_OLDER {
            before.remove(before.len() - 2);
        }
        // A device linked by an older command has not noted its line yet.
        let line = home.join(LINE);
        let noted = match read_secret(&line) {
            Some(_) => Ok(()),
            None => write_secret(&line, before.last().map_or("", String::as_str)),
        };
        if let Err(m) = noted
            .and_then(|()| write_secret(&home.join(OLDER), &before.join("\n")))
            .and_then(|()| write_secret(&home.join(TOKEN), &next))
        {
            return Some(format!("Could not keep the hub's new secret ({m})."));
        }
        changed = true;
    }
    let _ = write_secret(&home.join(TAKEN), &entry);
    changed.then(|| "The hub's secret was changed. This device has the new one.".to_string())
}

/// An admin device gives a hub that cannot read the circle its new secret.
/// Says nothing when there is nothing to say.
pub fn send(p: &Profile, home: &Path) -> Option<String> {
    let url = HubUrl::parse(p.hub()?).ok()?;
    let hub_public = url.hub_public?;
    let me = p.channel_public();
    let roster = p.hub_roster().ok()?;
    if !roster.devices.iter().any(|(k, admin)| *admin && *k == me) {
        return None;
    }
    let record = p.hub_secret()?;
    let mark = format!(
        "{} {}",
        hex::encode(&hub_public),
        hex::encode(&record.entry.0)
    );
    if read_secret(&home.join(SENT)).as_deref() == Some(mark.as_str()) {
        return None;
    }
    let link = link_for(home, p.channel_secret(), hub_public).ok()?;
    let client = HttpStore::secure_with_retry(url, link, Retry::default());
    crate::usage::track(client.stats());
    let said = match client.send_secret(record.removals, &record.secret) {
        Ok(SecretSent::Taken) => Some("The hub has the circle's new secret.".to_string()),
        Ok(SecretSent::Older) => None,
        Ok(SecretSent::NotSupported) => {
            return Some(
                "This hub is too old to change its secret. Update it, then run `kibiina sync` again. Until then a removed device keeps a link line that works."
                    .to_string(),
            );
        }
        Err(e) => {
            return Some(format!(
                "Could not give the hub the new secret ({e}). The next `kibiina sync` tries again."
            ));
        }
    };
    let _ = write_secret(&home.join(SENT), &mark);
    said
}

/// A hub that is a member reads the secret from its own copy of the circle, so
/// nothing extra travels.
pub fn give_own_hub(p: &Profile, home: &Path, secrets: &Secrets) {
    let Some(record) = p.hub_secret() else { return };
    let entry = hex::encode(&record.entry.0);
    if read_secret(&home.join(HUB_TAKEN)).as_deref() == Some(entry.as_str()) {
        return;
    }
    match secrets.add(record.removals, record.secret) {
        // An older one than the hub holds is done with too.
        Ok(_) | Err(kibiina_net::SecretsError::Stale { .. }) => {
            let _ = write_secret(&home.join(HUB_TAKEN), &entry);
        }
        Err(kibiina_net::SecretsError::Save) => {
            eprintln!("kibiina: could not save the hub's new secret; trying again later");
        }
    }
}

/// The hub threw its secrets away: the circle's old record must not bring one
/// back.
pub fn hub_forgot(p: &Profile, home: &Path) {
    if let Some(record) = p.hub_secret() {
        let _ = write_secret(&home.join(HUB_TAKEN), &hex::encode(&record.entry.0));
    }
}
