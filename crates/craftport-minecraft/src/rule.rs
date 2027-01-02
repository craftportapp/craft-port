// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;

use craftport_common::{arch::Arch, platform::Os};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleAction {
    Allow,
    Disallow,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OsRule {
    pub name: Option<String>,
    pub arch: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub action: RuleAction,
    pub os: Option<OsRule>,
    pub features: Option<HashMap<String, bool>>,
}

impl Rule {
    pub fn matches_platform(&self, os: Os, arch: Option<Arch>) -> bool {
        // Rules requiring optional features (e.g., demo mode) are disabled by default.
        if self.features.is_some() {
            return false;
        }

        if let Some(os_rule) = &self.os {
            if let Some(name) = &os_rule.name
                && name != os.mojang_name()
            {
                return false;
            }

            // Mojang only uses `os.version` regexes for legacy OS X 10.5 and Windows 10 rules,
            // which never match Linux or modern macOS.
            // Absolute genius move — keeping the OS name as "osx" just to support a 2007 release.
            if os_rule.version.is_some() {
                return false;
            }

            if let Some(rule_arch) = &os_rule.arch
                && !arch.is_some_and(|target| Arch::from_mojang_arch(rule_arch) == Some(target))
            {
                return false;
            }
        }

        true
    }

    pub fn matches_current(&self) -> bool {
        self.matches_platform(Os::current(), Arch::current())
    }

    pub fn is_allowed_for(rules: &[Rule], os: Os, arch: Option<Arch>) -> bool {
        if rules.is_empty() {
            return true;
        }

        let mut action = RuleAction::Disallow;
        for rule in rules {
            if rule.matches_platform(os, arch) {
                action = rule.action;
            }
        }

        action == RuleAction::Allow
    }

    pub fn is_allowed(rules: &[Rule]) -> bool {
        Self::is_allowed_for(rules, Os::current(), Arch::current())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os_rule(name: Option<&str>, arch: Option<&str>, version: Option<&str>) -> Option<OsRule> {
        Some(OsRule {
            name: name.map(str::to_string),
            arch: arch.map(str::to_string),
            version: version.map(str::to_string),
        })
    }

    #[test]
    fn test_rule_matches_platform_features() {
        let mut features = HashMap::new();
        features.insert("is_demo_user".to_string(), true);

        let rule = Rule {
            action: RuleAction::Allow,
            os: None,
            features: Some(features),
        };
        assert!(!rule.matches_platform(Os::Linux, Some(Arch::X64)));
        assert!(!rule.matches_platform(Os::Macos, Some(Arch::Aarch64)));
        assert!(!rule.matches_current());
    }

    #[test]
    fn test_rule_matches_platform_os_name() {
        let linux_rule = Rule {
            action: RuleAction::Allow,
            os: os_rule(Some("linux"), None, None),
            features: None,
        };
        assert!(linux_rule.matches_platform(Os::Linux, Some(Arch::X64)));
        assert!(linux_rule.matches_platform(Os::Linux, None));
        assert!(!linux_rule.matches_platform(Os::Macos, Some(Arch::X64)));

        let windows_rule = Rule {
            action: RuleAction::Allow,
            os: os_rule(Some("windows"), None, None),
            features: None,
        };
        assert!(!windows_rule.matches_platform(Os::Linux, Some(Arch::X64)));
        assert!(!windows_rule.matches_platform(Os::Macos, Some(Arch::Aarch64)));

        let osx_rule = Rule {
            action: RuleAction::Allow,
            os: os_rule(Some("osx"), None, None),
            features: None,
        };
        assert!(!osx_rule.matches_platform(Os::Linux, Some(Arch::X64)));
        assert!(osx_rule.matches_platform(Os::Macos, Some(Arch::X64)));
        assert!(osx_rule.matches_platform(Os::Macos, Some(Arch::Aarch64)));
        assert!(osx_rule.matches_platform(Os::Macos, None));

        // Mojang rules use "osx", not "macos".
        let macos_name_rule = Rule {
            action: RuleAction::Allow,
            os: os_rule(Some("macos"), None, None),
            features: None,
        };
        assert!(!macos_name_rule.matches_platform(Os::Macos, Some(Arch::Aarch64)));

        let any_os_rule = Rule {
            action: RuleAction::Allow,
            os: None,
            features: None,
        };
        assert!(any_os_rule.matches_platform(Os::Linux, None));
        assert!(any_os_rule.matches_platform(Os::Macos, None));
    }

    #[test]
    fn test_rule_matches_platform_os_arch() {
        let arm64_osx = Rule {
            action: RuleAction::Allow,
            os: os_rule(Some("osx"), Some("arm64"), None),
            features: None,
        };
        assert!(arm64_osx.matches_platform(Os::Macos, Some(Arch::Aarch64)));
        assert!(!arm64_osx.matches_platform(Os::Macos, Some(Arch::X64)));
        assert!(!arm64_osx.matches_platform(Os::Macos, None));
        assert!(!arm64_osx.matches_platform(Os::Linux, Some(Arch::Aarch64)));

        let x64_linux = Rule {
            action: RuleAction::Allow,
            os: os_rule(Some("linux"), Some("x86_64"), None),
            features: None,
        };
        assert!(x64_linux.matches_platform(Os::Linux, Some(Arch::X64)));
        assert!(!x64_linux.matches_platform(Os::Linux, Some(Arch::Aarch64)));
        assert!(!x64_linux.matches_platform(Os::Linux, None));

        // Unrecognized/32-bit arch must never match, even when host arch is None.
        let x86_rule = Rule {
            action: RuleAction::Allow,
            os: os_rule(Some("linux"), Some("x86"), None),
            features: None,
        };
        assert!(!x86_rule.matches_platform(Os::Linux, Some(Arch::X64)));
        assert!(!x86_rule.matches_platform(Os::Linux, None));
    }

    #[test]
    fn test_rule_matches_platform_os_version_legacy_osx() {
        let allow_all = Rule {
            action: RuleAction::Allow,
            os: None,
            features: None,
        };
        let disallow_leopard = Rule {
            action: RuleAction::Disallow,
            os: os_rule(Some("osx"), None, Some("^10\\.5\\.\\d$")),
            features: None,
        };
        let allow_leopard = Rule {
            action: RuleAction::Allow,
            os: os_rule(Some("osx"), None, Some("^10\\.5\\.\\d$")),
            features: None,
        };

        // Modern LWJGL 2.9.4 rule: allow all, disallow OS X 10.5 -> allowed on modern macOS.
        assert!(Rule::is_allowed_for(
            &[allow_all, disallow_leopard],
            Os::Macos,
            Some(Arch::Aarch64)
        ));
        // Legacy LWJGL 2.9.2 rule: allow OS X 10.5 only -> rejected on modern macOS.
        assert!(!Rule::is_allowed_for(
            &[allow_leopard],
            Os::Macos,
            Some(Arch::X64)
        ));
    }

    #[test]
    fn test_is_allowed_empty_and_single_rule() {
        assert!(Rule::is_allowed_for(&[], Os::Linux, Some(Arch::X64)));
        assert!(Rule::is_allowed_for(&[], Os::Macos, Some(Arch::Aarch64)));
        assert!(Rule::is_allowed(&[]));

        let allow_linux = Rule {
            action: RuleAction::Allow,
            os: os_rule(Some("linux"), None, None),
            features: None,
        };
        assert!(Rule::is_allowed_for(
            std::slice::from_ref(&allow_linux),
            Os::Linux,
            Some(Arch::X64)
        ));
        assert!(!Rule::is_allowed_for(
            &[allow_linux],
            Os::Macos,
            Some(Arch::X64)
        ));

        let disallow_osx = Rule {
            action: RuleAction::Disallow,
            os: os_rule(Some("osx"), None, None),
            features: None,
        };
        assert!(!Rule::is_allowed_for(
            &[disallow_osx],
            Os::Macos,
            Some(Arch::Aarch64)
        ));
    }

    #[test]
    fn test_is_allowed_rule_chaining() {
        let base_disallow = Rule {
            action: RuleAction::Disallow,
            os: None,
            features: None,
        };
        let allow_linux = Rule {
            action: RuleAction::Allow,
            os: os_rule(Some("linux"), None, None),
            features: None,
        };
        let allow_osx = Rule {
            action: RuleAction::Allow,
            os: os_rule(Some("osx"), None, None),
            features: None,
        };
        assert!(Rule::is_allowed_for(
            &[base_disallow.clone(), allow_linux],
            Os::Linux,
            Some(Arch::X64)
        ));
        assert!(Rule::is_allowed_for(
            &[base_disallow, allow_osx],
            Os::Macos,
            Some(Arch::Aarch64)
        ));

        let base_allow = Rule {
            action: RuleAction::Allow,
            os: None,
            features: None,
        };
        let disallow_windows = Rule {
            action: RuleAction::Disallow,
            os: os_rule(Some("windows"), None, None),
            features: None,
        };
        assert!(Rule::is_allowed_for(
            &[base_allow.clone(), disallow_windows.clone()],
            Os::Linux,
            Some(Arch::X64)
        ));
        assert!(Rule::is_allowed_for(
            &[base_allow.clone(), disallow_windows],
            Os::Macos,
            Some(Arch::Aarch64)
        ));

        let disallow_linux = Rule {
            action: RuleAction::Disallow,
            os: os_rule(Some("linux"), None, None),
            features: None,
        };
        assert!(!Rule::is_allowed_for(
            &[base_allow.clone(), disallow_linux.clone()],
            Os::Linux,
            Some(Arch::X64)
        ));
        assert!(Rule::is_allowed_for(
            &[base_allow, disallow_linux],
            Os::Macos,
            Some(Arch::X64)
        ));
    }

    #[test]
    fn test_matches_current_and_is_allowed_follow_host_platform() {
        let current_rule = Rule {
            action: RuleAction::Allow,
            os: os_rule(Some(Os::current().mojang_name()), None, None),
            features: None,
        };
        assert!(current_rule.matches_current());
        assert!(Rule::is_allowed(&[current_rule]));
    }
}
