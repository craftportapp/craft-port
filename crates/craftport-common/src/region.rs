// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::env;

pub fn is_mainland_china() -> bool {
    // Environment variable bypass.
    if let Ok(val) = env::var("CRAFT_PORT_REGION") {
        match val.to_uppercase().as_str() {
            "CN" | "CHINA" => return true,
            _ => return false,
        }
    }

    // Check the system locale.
    if let Some(locale) = sys_locale::get_locale() {
        let normalized = locale.to_uppercase().replace('_', "-");

        if normalized.ends_with("-CN") || normalized.contains("-CN-") {
            return true;
        }
    }

    // Check the system time zone.
    if let Ok(tz) = iana_time_zone::get_timezone()
        && (tz == "Asia/Shanghai" || tz == "Asia/Urumqi" || tz == "PRC")
    {
        // The time zone is UTC+8 indicates mainland China.
        return true;
    }

    // Default to falling back to non-mainland-China.
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::TempEnv;

    #[test]
    fn test_is_mainland_china_env_override() {
        let mut env = TempEnv::lock_blocking();

        env.set("CRAFT_PORT_REGION", "CN");
        assert!(is_mainland_china());

        env.set("CRAFT_PORT_REGION", "china");
        assert!(is_mainland_china());

        env.set("CRAFT_PORT_REGION", "US");
        assert!(!is_mainland_china());

        env.set("CRAFT_PORT_REGION", "GLOBAL");
        assert!(!is_mainland_china());
    }

    #[test]
    fn test_is_mainland_china_fallback_deterministic() {
        let mut env = TempEnv::lock_blocking();
        env.remove("CRAFT_PORT_REGION");
        let first = is_mainland_china();
        let second = is_mainland_china();
        assert_eq!(first, second);
    }
}
