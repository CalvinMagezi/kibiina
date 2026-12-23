//! When to sync by itself. Every round costs data and battery, so the wait
//! doubles while nothing changes and drops back when something does.

use std::time::Duration;

/// What the app says about the phone or laptop (`host.state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Host {
    pub network: Network,
    pub metered: bool,
    pub on_battery: bool,
    pub foreground: bool,
    pub battery_percent: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Network {
    Wifi,
    Mobile,
    Other,
    None,
}

impl Default for Host {
    /// Until the app says otherwise: on a network, in front of the person.
    fn default() -> Self {
        Self {
            network: Network::Other,
            metered: false,
            on_battery: false,
            foreground: true,
            battery_percent: None,
        }
    }
}

/// What the person chose (`settings.set`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Choices {
    pub wifi_only: bool,
    /// Bytes a day with a keeper. 0 is no limit.
    pub daily_limit_bytes: u64,
    pub paused: bool,
}

/// Why the engine does not transfer by itself right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    Paused,
    NoNetwork,
    WifiOnly,
    DataLimit,
}

/// Whether a background round may run.
pub fn hold(host: &Host, choices: &Choices, used_today: u64) -> Option<Hold> {
    if choices.paused {
        Some(Hold::Paused)
    } else if host.network == Network::None {
        Some(Hold::NoNetwork)
    } else if choices.wifi_only && (host.metered || host.network == Network::Mobile) {
        Some(Hold::WifiOnly)
    } else if choices.daily_limit_bytes > 0 && used_today >= choices.daily_limit_bytes {
        Some(Hold::DataLimit)
    } else {
        None
    }
}

/// Seconds between rounds: the first wait, and the longest one.
const FRONT: (u64, u64) = (20, 5 * 60);
/// In the background a quiet day costs about 130 KB (48 rounds of 2.7 KB),
/// under the 200 KB target of `docs/app/PLAN.md`.
const BACK: (u64, u64) = (60, 30 * 60);
/// Below this on battery the longest wait doubles.
const LOW_BATTERY: u64 = 20;

/// The wait before the next round, after `quiet` rounds that changed nothing.
pub fn next_wait(host: &Host, quiet: u32) -> Duration {
    let (first, mut longest) = if host.foreground { FRONT } else { BACK };
    if host.on_battery && host.battery_percent.is_some_and(|p| p < LOW_BATTERY) {
        longest *= 2;
    }
    let secs = first.saturating_mul(1u64 << quiet.min(16));
    Duration::from_secs(secs.min(longest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_rounds_wait_longer_up_to_a_limit() {
        let host = Host::default();
        assert_eq!(next_wait(&host, 0).as_secs(), 20);
        assert_eq!(next_wait(&host, 1).as_secs(), 40);
        assert_eq!(next_wait(&host, 40).as_secs(), 300);
        let back = Host {
            foreground: false,
            ..host
        };
        assert_eq!(next_wait(&back, 40).as_secs(), 1800);
        let low = Host {
            on_battery: true,
            battery_percent: Some(10),
            ..back
        };
        assert_eq!(next_wait(&low, 40).as_secs(), 3600);
    }

    #[test]
    fn a_quiet_day_in_the_background_stays_under_the_data_target() {
        let back = Host {
            foreground: false,
            ..Host::default()
        };
        let (mut t, mut rounds) = (0u64, 0u64);
        while t < 86_400 {
            t += next_wait(&back, rounds.min(100) as u32).as_secs();
            rounds += 1;
        }
        assert!(rounds * 2_700 < 200_000, "{rounds} rounds");
    }

    #[test]
    fn the_person_and_the_network_hold_the_loop() {
        let host = Host::default();
        let mobile = Host {
            network: Network::Mobile,
            ..host
        };
        let none = Choices::default();
        assert_eq!(hold(&host, &none, 0), None);
        assert_eq!(hold(&mobile, &none, 0), None);
        let wifi = Choices {
            wifi_only: true,
            ..none
        };
        assert_eq!(hold(&mobile, &wifi, 0), Some(Hold::WifiOnly));
        let metered = Host {
            metered: true,
            network: Network::Wifi,
            ..host
        };
        assert_eq!(hold(&metered, &wifi, 0), Some(Hold::WifiOnly));
        let limit = Choices {
            daily_limit_bytes: 100,
            ..none
        };
        assert_eq!(hold(&host, &limit, 99), None);
        assert_eq!(hold(&host, &limit, 100), Some(Hold::DataLimit));
        let paused = Choices {
            paused: true,
            ..none
        };
        assert_eq!(hold(&host, &paused, 0), Some(Hold::Paused));
        let off = Host {
            network: Network::None,
            ..host
        };
        assert_eq!(hold(&off, &none, 0), Some(Hold::NoNetwork));
    }
}
