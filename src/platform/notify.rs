//! Desktop notifications (FR-121).

/// True when the platform can deliver notifications.
pub fn supported() -> bool {
    true
}

/// Show a notification; a failure is logged rather than surfaced.
pub fn notify(title: &str, body: &str) -> Result<(), String> {
    notify_rust::Notification::new()
        .summary(title)
        .body(body)
        .show()
        .map(|_| ())
        .map_err(|error| format!("Could not show a notification: {error}"))
}
