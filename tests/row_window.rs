//! The virtualized table's row-window mathematics (FR-040).
//!
//! The table never renders the whole list: `row_window` hands it one slice of
//! rows around the viewport, padded by `OVERSCAN` rows on each side. These
//! tests pin the invariants over a grid of list sizes, scroll offsets, and
//! viewport heights, plus an exhaustive small sweep.

use rustmission::state::{row_window, OVERSCAN};

/// The row height every grid case uses. 25 is exact in binary, so a half-row
/// offset is representable without rounding.
const ROW: f64 = 25.0;

/// The list sizes the grid covers, including an empty and a very large list.
const TOTALS: [usize; 6] = [0, 1, 9, 100, 2000, 100_000];

/// The viewport heights, in rows, the grid covers.
const VIEWPORT_ROWS: [f64; 4] = [0.0, 1.0, 10.0, 50.0];

/// Scroll offsets: the very top, half a row and a whole row in, the middle of
/// the list, and well past the end.
fn scroll_offsets(total: usize) -> [f64; 5] {
    let end = total as f64 * ROW;
    [0.0, ROW / 2.0, ROW, end / 2.0, end + 10.0 * ROW]
}

/// The first and last row the viewport `[scroll_top, scroll_top +
/// viewport_height)` touches, clamped to the list.
///
/// None when the viewport touches no row at all: an empty list, a zero-height
/// viewport, or a scroll at or past the end. A row that starts exactly at the
/// bottom edge is not visible and is not counted.
fn visible_span(
    total: usize,
    row_height: f64,
    scroll_top: f64,
    viewport_height: f64,
) -> Option<(usize, usize)> {
    if total == 0 || viewport_height <= 0.0 {
        return None;
    }
    let top = scroll_top.max(0.0);
    let first = (top / row_height).floor() as usize;
    if first >= total {
        return None;
    }
    let last = ((top + viewport_height) / row_height).ceil() as usize - 1;
    Some((first, last.min(total - 1)))
}

#[test]
fn an_empty_list_or_a_non_positive_row_height_has_no_window() {
    for row_height in [0.0, -1.0, -ROW] {
        for scroll in [0.0, ROW / 2.0, 12.0 * ROW] {
            for viewport in [0.0, ROW, 50.0 * ROW] {
                assert_eq!(row_window(0, ROW, scroll, viewport), 0..0);
                assert_eq!(row_window(1, row_height, scroll, viewport), 0..0);
                assert_eq!(row_window(500, row_height, scroll, viewport), 0..0);
                assert_eq!(
                    row_window(100_000, row_height, scroll, viewport),
                    0..0,
                    "a degenerate row height never yields rows for {row_height}"
                );
            }
        }
    }
}

#[test]
fn the_window_never_leaves_the_list_and_never_exceeds_the_viewport_plus_the_overscan() {
    for total in TOTALS {
        for scroll in scroll_offsets(total) {
            for viewport_rows in VIEWPORT_ROWS {
                let viewport = viewport_rows * ROW;
                let window = row_window(total, ROW, scroll, viewport);

                assert!(
                    window.start <= window.end,
                    "reversed window {window:?} for total {total}, scroll {scroll}, viewport {viewport}"
                );
                assert!(
                    window.end <= total,
                    "window {window:?} runs past the list of {total}"
                );

                // The rows the viewport can show, plus the one partially
                // scrolled into view at the top, plus 8 rows on each side.
                let span = (viewport.max(0.0) / ROW).ceil() as usize + 1;
                assert!(
                    window.len() <= span + 2 * OVERSCAN,
                    "window {window:?} is longer than {span} rows plus two overscans"
                );

                if total > 0 {
                    let first = (scroll.max(0.0) / ROW).floor() as usize;
                    assert!(
                        window.start >= first.saturating_sub(OVERSCAN).min(total),
                        "window {window:?} starts more than {OVERSCAN} rows above the viewport"
                    );
                    assert!(
                        window.end <= (first + span + OVERSCAN).min(total),
                        "window {window:?} ends more than {OVERSCAN} rows below the viewport"
                    );
                }
            }
        }
    }
}

#[test]
fn the_window_contains_every_row_the_viewport_touches() {
    for total in TOTALS.into_iter().filter(|total| *total > 0) {
        for scroll in scroll_offsets(total) {
            for viewport_rows in VIEWPORT_ROWS.into_iter().filter(|rows| *rows > 0.0) {
                let viewport = viewport_rows * ROW;
                let Some((first, last)) = visible_span(total, ROW, scroll, viewport) else {
                    continue;
                };
                let window = row_window(total, ROW, scroll, viewport);

                assert!(
                    window.contains(&first),
                    "the first visible row {first} is outside {window:?}"
                );
                assert!(
                    window.contains(&last),
                    "the last visible row {last} is outside {window:?}"
                );
                // The padding is overscan only: no more than OVERSCAN rows
                // beyond each visible edge.
                assert!(
                    window.start >= first.saturating_sub(OVERSCAN),
                    "window {window:?} reaches more than {OVERSCAN} rows above row {first}"
                );
                let span = (viewport / ROW).ceil() as usize + 1;
                assert!(
                    window.end <= (first + span + OVERSCAN).min(total),
                    "window {window:?} reaches more than {OVERSCAN} rows below row {last}"
                );
            }
        }
    }
}

#[test]
fn scrolling_past_the_end_clamps_to_the_tail_and_never_leaves_the_list() {
    for total in TOTALS {
        for extra_rows in [1.0, 3.5, 10.0, 1000.0] {
            let scroll = (total as f64 + extra_rows) * ROW;
            for viewport_rows in VIEWPORT_ROWS {
                let window = row_window(total, ROW, scroll, viewport_rows * ROW);

                assert!(
                    window.start <= window.end,
                    "reversed window {window:?} for total {total}, scroll {scroll}"
                );
                assert!(
                    window.end == total,
                    "a scroll past the end stops at the tail: {window:?} for total {total}"
                );
                if total > 0 {
                    assert!(
                        window.start >= total.saturating_sub(OVERSCAN),
                        "a past-the-end scroll shows only the tail: {window:?} for total {total}"
                    );
                }
            }
        }
    }
}

#[test]
fn an_exhaustive_sweep_never_panics_and_always_stays_in_range() {
    // A fractional row height keeps the arithmetic away from whole-number
    // luck; the offsets are still integral (a row is the natural unit).
    let row_height = 17.5;
    for total in 0..=64usize {
        for offset_rows in 0..=(total as i64 + 16) {
            for fraction in [0.0, 0.5] {
                for viewport_rows in 1..=8 {
                    let scroll = (offset_rows as f64 + fraction) * row_height;
                    let viewport = viewport_rows as f64 * row_height;
                    let window = row_window(total, row_height, scroll, viewport);

                    assert!(
                        window.start <= window.end,
                        "reversed window {window:?} for total {total}, scroll {scroll}"
                    );
                    assert!(
                        window.end <= total,
                        "window {window:?} runs past the list of {total}"
                    );
                    let span = (viewport / row_height).ceil() as usize + 1;
                    assert!(
                        window.len() <= span + 2 * OVERSCAN,
                        "window {window:?} exceeds the viewport plus two overscans"
                    );
                    if let Some((first, last)) = visible_span(total, row_height, scroll, viewport) {
                        assert!(
                            window.contains(&first),
                            "row {first} is outside {window:?} for total {total}, scroll {scroll}"
                        );
                        assert!(
                            window.contains(&last),
                            "row {last} is outside {window:?} for total {total}, scroll {scroll}"
                        );
                    }
                }
            }
        }
    }
}
