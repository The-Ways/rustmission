//! Formatting rules (T034) - contracts/transmission-rpc.md 5, FR-035 - FR-037.

use rustmission::format::{
    clean_name, format_availability, format_bool, format_bytes, format_count_pair, format_date,
    format_duration, format_eta, format_percent, format_priority, format_ratio, format_speed,
    stable_hue, tracker_host,
};
use rustmission::persist::settings::SpeedUnit;

#[test]
fn sizes_use_binary_units() {
    assert_eq!(format_bytes(0), "0 B");
    assert_eq!(format_bytes(1023), "1023 B");
    assert_eq!(format_bytes(1024), "1 KB");
    assert_eq!(format_bytes(1536), "1.5 KB");
    assert_eq!(format_bytes(1_048_576), "1 MB");
    assert_eq!(format_bytes(1_073_741_824), "1 GB");
}

#[test]
fn byte_speeds_use_binary_units_and_zero_prints_zero() {
    assert_eq!(format_speed(0, SpeedUnit::Bytes), "0 B/s");
    assert_eq!(format_speed(512, SpeedUnit::Bytes), "512 B/s");
    assert_eq!(format_speed(1024, SpeedUnit::Bytes), "1 KB/s");
    assert_eq!(format_speed(1_048_576, SpeedUnit::Bytes), "1 MB/s");
}

#[test]
fn bit_speeds_multiply_by_eight_and_use_decimal_units() {
    assert_eq!(format_speed(0, SpeedUnit::Bits), "0 b/s");
    assert_eq!(format_speed(1, SpeedUnit::Bits), "8 b/s");
    assert_eq!(format_speed(500, SpeedUnit::Bits), "4 kb/s");
    assert_eq!(format_speed(1_048_576, SpeedUnit::Bits), "8.4 Mb/s");
}

#[test]
fn dates_are_short_local_timestamps() {
    assert_eq!(format_date(1_791_995_400, 0), "14 Oct 2026 16:30");
    assert_eq!(format_date(1_791_995_400, 3600), "14 Oct 2026 17:30");
    assert_eq!(format_date(0, 0), "");
    assert_eq!(format_date(-5, 0), "");
}

#[test]
fn durations_are_relative_phrases() {
    assert_eq!(format_duration(1), "1 second");
    assert_eq!(format_duration(30), "30 seconds");
    assert_eq!(format_duration(60), "1 minute");
    assert_eq!(format_duration(300), "5 minutes");
    assert_eq!(format_duration(7200), "2 hours");
    assert_eq!(format_duration(86_400), "1 day");
}

#[test]
fn ratios_have_two_decimals_and_blank_when_negative() {
    assert_eq!(format_ratio(1.5), "1.50");
    assert_eq!(format_ratio(0.0), "0.00");
    assert_eq!(format_ratio(-1.0), "");
    assert_eq!(format_ratio(f64::NAN), "");
    assert_eq!(format_ratio(f64::INFINITY), "");
}

#[test]
fn eta_is_blank_when_missing_below_one_second_or_beyond_thirty_days() {
    assert_eq!(format_eta(None), "");
    assert_eq!(format_eta(Some(0)), "");
    assert_eq!(format_eta(Some(1)), "1 second");
    assert_eq!(format_eta(Some(2_592_000)), "30 days");
    assert_eq!(format_eta(Some(2_592_001)), "");
}

#[test]
fn percents_and_availability_have_one_decimal() {
    assert_eq!(format_percent(0.123), "12.3%");
    assert_eq!(format_percent(1.0), "100.0%");
    assert_eq!(format_percent(f64::NAN), "");
    assert_eq!(format_availability(Some(50.0)), "50.0%");
    assert_eq!(format_availability(None), "");
}

#[test]
fn names_lose_dots_and_underscores_and_a_leading_group_moves_to_the_end() {
    assert_eq!(clean_name("Foo.Bar_[GRP]"), "Foo Bar [GRP]");
    assert_eq!(clean_name("[GRP]Foo.Bar"), "Foo Bar [GRP]");
    assert_eq!(clean_name("Some_Movie.2024"), "Some Movie 2024");
    assert_eq!(clean_name("  spaced  "), "spaced");
    assert_eq!(clean_name("[GRP]"), "[GRP]");
}

#[test]
fn tracker_hosts_reduce_to_the_registrable_pair() {
    assert_eq!(
        tracker_host("http://tracker.example.com:6969/announce").as_deref(),
        Some("example.com")
    );
    assert_eq!(
        tracker_host("udp://tracker.openbittorrent.com:80/announce").as_deref(),
        Some("openbittorrent.com")
    );
    assert_eq!(tracker_host("http://localhost:9091/x"), None);
    assert_eq!(tracker_host("nonsense"), None);
}

#[test]
fn small_value_formatters() {
    assert_eq!(format_count_pair(3, 10), "3 of 10");
    assert_eq!(format_bool(true), "Yes");
    assert_eq!(format_bool(false), "No");
    assert_eq!(format_priority(-1), "Low");
    assert_eq!(format_priority(0), "Normal");
    assert_eq!(format_priority(1), "High");
    assert_eq!(stable_hue("movies"), stable_hue("movies"));
    assert!(stable_hue("movies") < 360);
}
