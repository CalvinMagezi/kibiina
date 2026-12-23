//! Times and sizes as the screens say them.

use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Local};

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn local(ms: u64) -> Option<DateTime<Local>> {
    Some(DateTime::from_timestamp_millis(i64::try_from(ms).ok()?)?.with_timezone(&Local))
}

/// "14:05" today, "23/12 14:05" before.
pub fn when(ms: u64, now: DateTime<Local>) -> Option<String> {
    let then = local(ms)?;
    let format = if then.date_naive() == now.date_naive() {
        "%H:%M"
    } else {
        "%d/%m %H:%M"
    };
    Some(then.format(format).to_string())
}

pub fn date(ms: u64) -> String {
    local(ms).map_or_else(String::new, |d| d.format("%d/%m/%Y").to_string())
}

/// Sizes as the screens say them: one decimal at most.
pub fn size(bytes: u64) -> String {
    let (unit, one) = match bytes {
        0..1_000_000 => ("KB", 1_000.0),
        1_000_000..1_000_000_000 => ("MB", 1_000_000.0),
        _ => ("GB", 1_000_000_000.0),
    };
    let n = (bytes as f64 / one * 10.0).round() / 10.0;
    format!("{n} {unit}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_times_read_plainly() {
        assert_eq!(size(0), "0 KB");
        assert_eq!(size(18_400), "18.4 KB");
        assert_eq!(size(2_500_000), "2.5 MB");
        assert_eq!(size(1_000_000_000), "1 GB");
        let now = Local::now();
        let today = when(now.timestamp_millis() as u64, now).unwrap();
        assert_eq!(today.len(), 5);
        let before = when(now.timestamp_millis() as u64 - 40 * 86_400_000, now).unwrap();
        assert_eq!(before.len(), 11);
    }
}
