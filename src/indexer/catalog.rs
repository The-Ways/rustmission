//! The indexers the add form offers as a starting point.
//!
//! These are Prowlarr's own pure-Torznab presets. Prowlarr also ships a
//! catalogue of more than five hundred trackers, but every entry in it is a
//! Cardigann definition - a YAML program that scrapes one site's HTML or
//! private API - and rustmission implements the Torznab protocol only, so that
//! catalogue is out of scope (SPEC.md §Out of scope, docs/DECISIONS.md
//! 2026-10-20). An indexer here is a Torznab endpoint and nothing else.
//!
//! The three endpoints were not verified from the build machine: no Torznab
//! host resolved or answered there (docs/validation.md). They are the values
//! Prowlarr itself ships, and a user replaces them with their own tracker.

use crate::indexer::map::DEFAULT_API_PATH;
use crate::indexer::types::Preset;

/// The presets, in the order the form lists them.
pub const PRESETS: &[Preset] = &[
    Preset {
        name: "Anime Tosho",
        base_url: "https://feed.animetosho.org",
        api_path: DEFAULT_API_PATH,
    },
    Preset {
        name: "Torrent Network",
        base_url: "https://tntracker.org",
        api_path: "/api/torznab/api",
    },
    Preset {
        name: "Custom Torznab",
        base_url: "",
        api_path: DEFAULT_API_PATH,
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::indexer::map::normalize_base_url;

    #[test]
    fn every_preset_has_a_usable_shape() {
        assert!(!PRESETS.is_empty());
        for preset in PRESETS {
            assert!(!preset.name.is_empty());
            if !preset.base_url.is_empty() {
                assert!(
                    normalize_base_url(preset.base_url).is_some(),
                    "{} is not a URL",
                    preset.base_url
                );
            }
            assert!(preset.api_path.starts_with('/'));
        }
    }

    #[test]
    fn the_custom_entry_has_no_url() {
        let custom = PRESETS
            .iter()
            .find(|preset| preset.name == "Custom Torznab")
            .expect("a custom entry");
        assert!(custom.base_url.is_empty());
    }
}
