// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use oo7::Keyring;
use parking_lot::RwLock;
use thiserror::Error;

pub const SERVICE_NAME: &str = "craft-port";

#[derive(Debug, Error)]
pub enum KeyringError {
    #[error("{0}")]
    Keyring(#[from] oo7::Error),
}

pub async fn set_secret(
    label: &str,
    attr_key: &str,
    attr_val: &str,
    secret: &str,
) -> Result<(), KeyringError> {
    let keyring = open_unlocked_keyring().await?;
    let attrs = [("service", SERVICE_NAME), (attr_key, attr_val)];

    keyring
        .create_item(label, &attrs, oo7::Secret::text(secret), true)
        .await?;

    Ok(())
}

pub async fn get_secret(attr_key: &str, attr_val: &str) -> Result<Option<Vec<u8>>, KeyringError> {
    let keyring = open_unlocked_keyring().await?;
    let attrs = [("service", SERVICE_NAME), (attr_key, attr_val)];
    let items = keyring.search_items(&attrs).await?;
    let Some(item) = items.into_iter().next() else {
        return Ok(None);
    };

    let secret = item.secret().await?;
    Ok(Some(secret.as_bytes().to_vec()))
}

pub async fn delete_secret(attr_key: &str, attr_val: &str) -> Result<(), KeyringError> {
    let keyring = open_unlocked_keyring().await?;
    let attrs = [("service", SERVICE_NAME), (attr_key, attr_val)];
    keyring.delete(&attrs).await?;
    Ok(())
}

async fn open_unlocked_keyring() -> Result<Keyring, KeyringError> {
    let keyring = Keyring::new().await?;
    if keyring.is_locked().await? {
        keyring.unlock().await?;
    }
    Ok(keyring)
}

#[derive(Debug, Default)]
enum CacheState {
    #[default]
    Unloaded,
    Loaded(Option<String>),
}

pub struct CachedSecret {
    label: &'static str,
    attr_key: &'static str,
    attr_val: &'static str,
    env_var: &'static str,
    default_value: Option<&'static str>,
    cache: RwLock<CacheState>,
}

impl CachedSecret {
    pub const fn new(
        label: &'static str,
        attr_key: &'static str,
        attr_val: &'static str,
        env_var: &'static str,
        default_value: Option<&'static str>,
    ) -> Self {
        Self {
            label,
            attr_key,
            attr_val,
            env_var,
            default_value,
            cache: RwLock::new(CacheState::Unloaded),
        }
    }

    pub fn custom(&self) -> Option<String> {
        match &*self.cache.read() {
            CacheState::Loaded(val) => val.clone(),
            CacheState::Unloaded => None,
        }
    }

    /// Loads the custom secret from the keyring once and caches the result.
    /// Subsequent calls return the cached value directly without querying `oo7`.
    pub async fn load(&self) -> Result<Option<String>, KeyringError> {
        if let CacheState::Loaded(val) = &*self.cache.read() {
            return Ok(val.clone());
        }

        let val = get_secret(self.attr_key, self.attr_val)
            .await?
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let mut cache = self.cache.write();
        match &*cache {
            CacheState::Loaded(existing) => Ok(existing.clone()),
            CacheState::Unloaded => {
                *cache = CacheState::Loaded(val.clone());
                Ok(val)
            }
        }
    }

    pub async fn save(&self, raw: &str) -> Result<(), KeyringError> {
        let trimmed = raw.trim();

        if trimmed.is_empty() {
            return self.delete().await;
        }

        set_secret(self.label, self.attr_key, self.attr_val, trimmed).await?;
        *self.cache.write() = CacheState::Loaded(Some(trimmed.to_string()));
        Ok(())
    }

    pub async fn delete(&self) -> Result<(), KeyringError> {
        delete_secret(self.attr_key, self.attr_val).await?;
        *self.cache.write() = CacheState::Loaded(None);
        Ok(())
    }

    /// Uses the user-configured value first, falling back to the environment variable,
    /// and then the compile-time default.
    pub fn resolve(&self) -> Option<String> {
        if let Some(custom) = self.custom() {
            return Some(custom);
        }

        std::env::var(self.env_var)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|v| !v.is_empty())
            .or_else(|| {
                self.default_value
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(str::to_string)
            })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    struct EnvGuard {
        key: &'static str,
        original: Option<String>,
    }

    impl EnvGuard {
        fn set(key: &'static str, val: &str) -> Self {
            let original = std::env::var(key).ok();
            // SAFETY: Tests serialize env access via ENV_LOCK.
            unsafe {
                std::env::set_var(key, val);
            }
            Self { key, original }
        }

        fn remove(key: &'static str) -> Self {
            let original = std::env::var(key).ok();
            // SAFETY: Tests serialize env access via ENV_LOCK.
            unsafe {
                std::env::remove_var(key);
            }
            Self { key, original }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            // SAFETY: Tests serialize env access via ENV_LOCK.
            unsafe {
                match &self.original {
                    Some(val) => std::env::set_var(self.key, val),
                    None => std::env::remove_var(self.key),
                }
            }
        }
    }

    #[test]
    fn test_service_name_constant() {
        assert_eq!(SERVICE_NAME, "craft-port");
    }

    #[test]
    fn test_keyring_error_from_oo7_and_display() {
        let oo7_err = oo7::Error::from(oo7::dbus::Error::NotFound("item".to_string()));
        let expected = oo7_err.to_string();
        let err = KeyringError::from(oo7_err);
        assert_eq!(err.to_string(), expected);
    }

    #[test]
    fn test_cached_secret_resolve_priority_and_trimming() {
        const TEST_ENV: &str = "CRAFTPORT_TEST_CACHED_SECRET";
        let _lock = ENV_LOCK.lock().expect("lock test env mutex");

        let with_default = CachedSecret::new(
            "Test Secret",
            "kind",
            "test-secret",
            TEST_ENV,
            Some("  default-secret \n"),
        );
        let blank_default = CachedSecret::new(
            "Blank Default Secret",
            "kind",
            "test-secret-blank",
            TEST_ENV,
            Some("   \t\n "),
        );
        let no_default = CachedSecret::new(
            "No Default Secret",
            "kind",
            "test-secret-none",
            TEST_ENV,
            None,
        );

        // Unloaded cache returns None from custom().
        assert_eq!(with_default.custom(), None);

        {
            let _env = EnvGuard::remove(TEST_ENV);
            assert_eq!(with_default.resolve().as_deref(), Some("default-secret"));
            assert_eq!(blank_default.resolve(), None);
            assert_eq!(no_default.resolve(), None);
        }

        // Non-empty env overrides default and is trimmed.
        {
            let _env = EnvGuard::set(TEST_ENV, "  env-secret \t");
            assert_eq!(with_default.resolve().as_deref(), Some("env-secret"));
            assert_eq!(blank_default.resolve().as_deref(), Some("env-secret"));
            assert_eq!(no_default.resolve().as_deref(), Some("env-secret"));
        }

        // Whitespace-only env falls back to default.
        {
            let _env = EnvGuard::set(TEST_ENV, "  \t\n ");
            assert_eq!(with_default.resolve().as_deref(), Some("default-secret"));
            assert_eq!(blank_default.resolve(), None);
            assert_eq!(no_default.resolve(), None);
        }

        // Cached custom value overrides both env and default.
        {
            let _env = EnvGuard::set(TEST_ENV, "env-secret");
            *with_default.cache.write() = CacheState::Loaded(Some("custom-secret".to_string()));
            assert_eq!(with_default.custom().as_deref(), Some("custom-secret"));
            assert_eq!(with_default.resolve().as_deref(), Some("custom-secret"));

            // Loaded(None) falls back to env.
            *with_default.cache.write() = CacheState::Loaded(None);
            assert_eq!(with_default.custom(), None);
            assert_eq!(with_default.resolve().as_deref(), Some("env-secret"));
        }

        // Loaded(None) with env removed falls back to default.
        {
            let _env = EnvGuard::remove(TEST_ENV);
            assert_eq!(with_default.resolve().as_deref(), Some("default-secret"));
        }
    }

    #[tokio::test]
    async fn test_cached_secret_load_uses_loaded_cache() {
        let secret = CachedSecret::new(
            "Cached Test Secret",
            "kind",
            "cached-test-secret",
            "CRAFTPORT_TEST_UNUSED_ENV",
            Some("default-val"),
        );

        *secret.cache.write() = CacheState::Loaded(Some("cached-val".to_string()));
        assert_eq!(
            secret
                .load()
                .await
                .expect("loaded Some cache should return without keyring access")
                .as_deref(),
            Some("cached-val")
        );

        *secret.cache.write() = CacheState::Loaded(None);
        assert_eq!(
            secret
                .load()
                .await
                .expect("loaded None cache should return without keyring access"),
            None
        );
    }
}
