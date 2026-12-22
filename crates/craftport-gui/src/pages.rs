// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use craftport_core::ModLoader;

use crate::t;

pub mod accounts;
pub mod download;
pub mod export;
pub mod home;
pub mod installer;
pub mod instance_detail;
pub mod instances;
pub mod settings;
pub mod tasks;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
enum LoadState {
    /// Not yet loaded (initial lazy-load state)
    #[default]
    Idle,
    /// Currently fetching / reading from cache
    Loading,
    /// Successfully loaded
    Ready,
    /// Failed to load (retains localized error message for display and retry)
    Error(String),
}

impl LoadState {
    fn is_loading(&self) -> bool {
        matches!(self, LoadState::Loading)
    }

    fn content_page(&self, is_empty: bool) -> &'static str {
        match &self {
            LoadState::Idle | LoadState::Loading => "loading",
            LoadState::Error(_) => "error",
            LoadState::Ready => {
                if is_empty {
                    "empty"
                } else {
                    "list"
                }
            }
        }
    }

    fn error_message(&self) -> &str {
        match &self {
            LoadState::Error(e) => e,
            _ => "",
        }
    }
}

pub(crate) fn is_loader_compatible(selected: ModLoader, candidate: ModLoader) -> bool {
    selected == candidate || selected == ModLoader::Vanilla
}

pub(crate) fn loader_subtitle(
    selected: ModLoader,
    selected_version: Option<&str>,
    candidate: ModLoader,
) -> String {
    if selected == candidate {
        selected_version
            .map(str::to_owned)
            .unwrap_or_else(|| t!("instances-create-none", "None"))
    } else if is_loader_compatible(selected, candidate) {
        t!("instances-create-none", "None")
    } else {
        t!(
            "instances-create-loader-incompatible",
            "{candidate} is incompatible with {selected}",
            candidate = candidate.label(),
            selected = selected.label(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_load_state_default_and_is_loading() {
        assert_eq!(LoadState::default(), LoadState::Idle);
        assert!(!LoadState::Idle.is_loading());
        assert!(LoadState::Loading.is_loading());
        assert!(!LoadState::Ready.is_loading());
        assert!(!LoadState::Error("network error".to_string()).is_loading());
    }

    #[test]
    fn test_load_state_content_page() {
        for is_empty in [true, false] {
            assert_eq!(LoadState::Idle.content_page(is_empty), "loading");
            assert_eq!(LoadState::Loading.content_page(is_empty), "loading");
            assert_eq!(
                LoadState::Error("failed".to_string()).content_page(is_empty),
                "error"
            );
            assert_eq!(
                LoadState::Error(String::new()).content_page(is_empty),
                "error"
            );
        }

        assert_eq!(LoadState::Ready.content_page(true), "empty");
        assert_eq!(LoadState::Ready.content_page(false), "list");
    }

    #[test]
    fn test_load_state_error_message() {
        assert_eq!(LoadState::Idle.error_message(), "");
        assert_eq!(LoadState::Loading.error_message(), "");
        assert_eq!(LoadState::Ready.error_message(), "");
        assert_eq!(
            LoadState::Error("Network timeout".to_string()).error_message(),
            "Network timeout"
        );
        assert_eq!(LoadState::Error(String::new()).error_message(), "");
    }

    #[test]
    fn test_is_loader_compatible() {
        let all_loaders = [
            ModLoader::Vanilla,
            ModLoader::Fabric,
            ModLoader::Quilt,
            ModLoader::Forge,
            ModLoader::NeoForge,
        ];

        // Vanilla is compatible with every candidate loader
        for candidate in all_loaders {
            assert!(is_loader_compatible(ModLoader::Vanilla, candidate));
        }

        // Non-vanilla loaders are only compatible with themselves
        let modded = [
            ModLoader::Fabric,
            ModLoader::Quilt,
            ModLoader::Forge,
            ModLoader::NeoForge,
        ];
        for selected in modded {
            for candidate in all_loaders {
                assert_eq!(
                    is_loader_compatible(selected, candidate),
                    selected == candidate
                );
            }
        }
    }

    #[test]
    fn test_loader_subtitle() {
        // Selected matches candidate -> shows version or fallback "None"
        assert_eq!(
            loader_subtitle(ModLoader::Fabric, Some("0.16.10"), ModLoader::Fabric),
            "0.16.10"
        );
        assert_eq!(
            loader_subtitle(ModLoader::Fabric, None, ModLoader::Fabric),
            "None"
        );

        // Vanilla selected -> all candidates show "None"
        assert_eq!(
            loader_subtitle(ModLoader::Vanilla, None, ModLoader::Forge),
            "None"
        );
        assert_eq!(
            loader_subtitle(ModLoader::Vanilla, None, ModLoader::NeoForge),
            "None"
        );

        // Incompatible candidate -> explains incompatibility referencing both loader names
        let subtitle = loader_subtitle(ModLoader::Fabric, Some("0.16.10"), ModLoader::Forge);
        assert!(subtitle.contains("Forge"));
        assert!(subtitle.contains("Fabric"));

        let quilt_vs_neoforge =
            loader_subtitle(ModLoader::Quilt, Some("0.26.4"), ModLoader::NeoForge);
        assert!(quilt_vs_neoforge.contains("NeoForge"));
        assert!(quilt_vs_neoforge.contains("Quilt"));
    }
}
