//! Window geometry capture and restore (FR-112, FR-113).

use super::settings::{
    WindowBounds, DEFAULT_WINDOW_HEIGHT, DEFAULT_WINDOW_WIDTH, MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH,
};

/// A monitor's usable area in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayRect {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
}

impl DisplayRect {
    /// Whether a point falls inside this display.
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x
            && y >= self.y
            && x < self.x + self.width as i32
            && y < self.y + self.height as i32
    }
}

/// Enforce the documented minimum size.
pub fn clamp_size(bounds: WindowBounds) -> WindowBounds {
    WindowBounds {
        width: bounds.width.max(MIN_WINDOW_WIDTH),
        height: bounds.height.max(MIN_WINDOW_HEIGHT),
        ..bounds
    }
}

/// Fit stored bounds onto the current displays.
///
/// Bounds whose top-left corner falls on no display are centred on the primary
/// display; bounds that fit nowhere are replaced by the documented default.
pub fn resolve(bounds: WindowBounds, displays: &[DisplayRect]) -> WindowBounds {
    let bounds = clamp_size(bounds);
    let primary = match displays.first() {
        Some(display) => *display,
        None => return WindowBounds::default(),
    };
    if displays
        .iter()
        .any(|display| display.contains(bounds.x, bounds.y))
    {
        return bounds;
    }
    if bounds.x == 0
        && bounds.y == 0
        && bounds.width == DEFAULT_WINDOW_WIDTH
        && bounds.height == DEFAULT_WINDOW_HEIGHT
    {
        return bounds;
    }
    let width = bounds.width.min(primary.width.max(MIN_WINDOW_WIDTH));
    let height = bounds.height.min(primary.height.max(MIN_WINDOW_HEIGHT));
    WindowBounds {
        x: primary.x + ((primary.width.saturating_sub(width)) / 2) as i32,
        y: primary.y + ((primary.height.saturating_sub(height)) / 2) as i32,
        width,
        height,
        ..bounds
    }
}

/// Capture the live window geometry.
pub fn capture(
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    maximized: bool,
    fullscreen: bool,
) -> WindowBounds {
    clamp_size(WindowBounds {
        x,
        y,
        width,
        height,
        maximized,
        fullscreen,
    })
}
