//! Magnet-link handling and the `magnet:` protocol registration (FR-125, FR-126).

/// True when the current target offers a runtime magnet registration.
pub fn supported() -> bool {
    #[cfg(target_os = "linux")]
    {
        // Linux packaging registers the scheme through the desktop entry instead.
        false
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

/// Register or unregister this application as the `magnet:` handler.
///
/// On macOS the scheme is declared by the bundle's `CFBundleURLTypes`, so there
/// is nothing to change at runtime; on Windows the per-user registry key is
/// written or removed; on Linux the control is hidden and this is a no-op.
pub fn register_handler(enabled: bool) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let key = r"HKCU\Software\Classes\magnet";
        let status = if enabled {
            std::process::Command::new("reg")
                .args(["add", key, "/ve", "/d", "URL:magnet protocol", "/f"])
                .status()
        } else {
            std::process::Command::new("reg")
                .args(["delete", key, "/f"])
                .status()
        };
        match status {
            Ok(status) if status.success() => Ok(()),
            Ok(status) => Err(format!(
                "The magnet registration command exited with {status}"
            )),
            Err(error) => Err(format!("Could not change the magnet registration: {error}")),
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = enabled;
        Ok(())
    }
}

/// The info hash carried by a magnet link, upper-case hex when it can be read.
pub fn magnet_hash(magnet: &str) -> Option<String> {
    crate::transmission::map::parse_magnet(magnet)
        .ok()
        .map(|metainfo| metainfo.info_hash)
}

/// True when the argument looks like a magnet link.
pub fn is_magnet(argument: &str) -> bool {
    argument
        .trim_start()
        .to_ascii_lowercase()
        .starts_with("magnet:")
}
