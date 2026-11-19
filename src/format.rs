//! Presentation formatting shared by the table, the details panel, and the footer.
//!
//! Every rule here comes from contracts/transmission-rpc.md 5 and is unit
//! tested in tests/format.rs.

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

static LOCAL_OFFSET_SECONDS: OnceLock<i32> = OnceLock::new();

/// Capture the machine's UTC offset once, on the main thread, before any
/// worker threads start. Falls back to UTC when it is indeterminate.
pub fn init_local_offset() -> i32 {
    *LOCAL_OFFSET_SECONDS.get_or_init(|| {
        time::UtcOffset::current_local_offset()
            .map(|offset| offset.whole_seconds())
            .unwrap_or(0)
    })
}

/// The cached offset in seconds east of UTC.
pub fn local_offset_seconds() -> i32 {
    *LOCAL_OFFSET_SECONDS.get_or_init(|| 0)
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Civil date from a count of days since 1970-01-01 (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// A short absolute local timestamp: `14 Oct 2026 16:30`.
pub fn format_date(unix_seconds: i64, offset_seconds: i32) -> String {
    if unix_seconds <= 0 {
        return String::new();
    }
    let local = unix_seconds + offset_seconds as i64;
    let days = local.div_euclid(86_400);
    let seconds_of_day = local.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = seconds_of_day / 3600;
    let minute = (seconds_of_day % 3600) / 60;
    format!(
        "{day} {} {year} {hour:02}:{minute:02}",
        MONTHS[(month as usize).saturating_sub(1).min(11)]
    )
}

/// A short absolute local timestamp using the machine's offset.
pub fn format_date_local(unix_seconds: i64) -> String {
    format_date(unix_seconds, local_offset_seconds())
}

/// A compact relative phrase: `2 hours`, `5 minutes`.
pub fn format_duration(seconds: u64) -> String {
    let (value, unit) = if seconds < 60 {
        (seconds, "second")
    } else if seconds < 3600 {
        (seconds / 60, "minute")
    } else if seconds < 86_400 {
        (seconds / 3600, "hour")
    } else {
        (seconds / 86_400, "day")
    };
    if value == 1 {
        format!("1 {unit}")
    } else {
        format!("{value} {unit}s")
    }
}

/// One fraction digit, with a trailing `.0` removed.
fn scaled(value: f64) -> String {
    let text = format!("{value:.1}");
    text.strip_suffix(".0").map(str::to_string).unwrap_or(text)
}

/// A size in binary byte units: `1.5 MB`, `0 B`.
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut index = 0;
    while value >= 1024.0 && index + 1 < UNITS.len() {
        value /= 1024.0;
        index += 1;
    }
    if index == 0 {
        format!("{bytes} B")
    } else {
        format!("{} {}", scaled(value), UNITS[index])
    }
}

/// Speed unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpeedUnit {
    /// Binary byte units.
    #[default]
    Bytes,
    /// Decimal bit units.
    Bits,
}

/// A rate: binary byte units, or decimal bit units (FR-034).
pub fn format_speed(bytes_per_second: u64, unit: SpeedUnit) -> String {
    match unit {
        SpeedUnit::Bytes => {
            const UNITS: [&str; 5] = ["B/s", "KB/s", "MB/s", "GB/s", "TB/s"];
            let mut value = bytes_per_second as f64;
            let mut index = 0;
            while value >= 1024.0 && index + 1 < UNITS.len() {
                value /= 1024.0;
                index += 1;
            }
            if index == 0 {
                format!("{bytes_per_second} B/s")
            } else {
                format!("{} {}", scaled(value), UNITS[index])
            }
        }
        SpeedUnit::Bits => {
            const UNITS: [&str; 5] = ["b/s", "kb/s", "Mb/s", "Gb/s", "Tb/s"];
            let mut value = bytes_per_second as f64 * 8.0;
            let mut index = 0;
            while value >= 1000.0 && index + 1 < UNITS.len() {
                value /= 1000.0;
                index += 1;
            }
            if index == 0 {
                format!("{} b/s", bytes_per_second * 8)
            } else {
                format!("{} {}", scaled(value), UNITS[index])
            }
        }
    }
}

/// `1.50`; blank when the daemon reports a negative ratio.
pub fn format_ratio(ratio: f64) -> String {
    if !ratio.is_finite() || ratio < 0.0 {
        return String::new();
    }
    format!("{ratio:.2}")
}

/// `12.3%`.
pub fn format_percent(percent: f64) -> String {
    if !percent.is_finite() {
        return String::new();
    }
    format!("{:.1}%", percent * 100.0)
}

/// One decimal percent, or blank when the value is unknown.
pub fn format_availability(percent: Option<f64>) -> String {
    match percent {
        Some(value) if value.is_finite() => format!("{value:.1}%"),
        _ => String::new(),
    }
}

/// The ETA column: blank when missing, below one second, or beyond 30 days.
pub fn format_eta(eta: Option<u64>) -> String {
    const THIRTY_DAYS: u64 = 30 * 86_400;
    match eta {
        Some(seconds) if (1..=THIRTY_DAYS).contains(&seconds) => format_duration(seconds),
        _ => String::new(),
    }
}

/// `N of M` for the Peers and Seeds columns.
pub fn format_count_pair(count: u32, total: u32) -> String {
    format!("{count} of {total}")
}

/// `Yes` / `No` for the boolean columns.
pub fn format_bool(value: bool) -> &'static str {
    if value {
        "Yes"
    } else {
        "No"
    }
}

/// The bandwidth priority label.
pub fn format_priority(priority: i8) -> &'static str {
    match priority {
        -1 => "Low",
        1 => "High",
        _ => "Normal",
    }
}

/// The display name: dots and underscores become spaces, a leading group moves
/// to the end, then trim. No lowercasing and no release-tag scrubber.
pub fn clean_name(name: &str) -> String {
    let replaced: String = name
        .chars()
        .map(|character| {
            if character == '.' || character == '_' {
                ' '
            } else {
                character
            }
        })
        .collect();
    let trimmed = replaced.trim();
    if trimmed.starts_with('[') {
        if let Some(close) = trimmed.find(']') {
            let group = &trimmed[..=close];
            let rest = trimmed[close + 1..].trim();
            if !rest.is_empty() {
                return format!("{rest} {group}");
            }
        }
    }
    trimmed.to_string()
}

/// The registrable-looking host of an announce URL, or None when it does not
/// match the documented shape.
pub fn tracker_host(url: &str) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    let scheme_end = lower.find("://")?;
    if scheme_end == 0 || !lower[..scheme_end].chars().all(|c| c.is_ascii_lowercase()) {
        return None;
    }
    let rest = &lower[scheme_end + 3..];
    let host_end = rest.find(['/', ':']).unwrap_or(rest.len());
    let host = &rest[..host_end];
    let labels: Vec<&str> = host
        .split('.')
        .filter(|label| {
            !label.is_empty()
                && label
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        })
        .collect();
    if labels.len() < 2 {
        return None;
    }
    let tld = labels[labels.len() - 1];
    if !tld.chars().all(|c| c.is_ascii_lowercase()) {
        return None;
    }
    Some(format!(
        "{}.{}",
        labels[labels.len() - 2],
        labels[labels.len() - 1]
    ))
}

/// A stable hue 0-359 for a label or tracker string.
pub fn stable_hue(value: &str) -> u16 {
    let mut hash: u32 = 2_166_136_261;
    for byte in value.as_bytes() {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    (hash % 360) as u16
}
