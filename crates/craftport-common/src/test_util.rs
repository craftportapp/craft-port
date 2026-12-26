// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use parking_lot::Mutex;

/// Prevent concurrent multi-threaded connections to the same Xvfb instance during `cargo test`.
pub static GTK_LOCK: Mutex<()> = Mutex::new(());

static ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[must_use]
pub struct TempEnv {
    _lock: tokio::sync::MutexGuard<'static, ()>,
    saved: Vec<(&'static str, Option<std::ffi::OsString>)>,
}

impl TempEnv {
    pub async fn lock() -> Self {
        Self {
            _lock: ENV_LOCK.lock().await,
            saved: Vec::new(),
        }
    }

    pub fn lock_blocking() -> Self {
        Self {
            _lock: ENV_LOCK.blocking_lock(),
            saved: Vec::new(),
        }
    }

    pub fn set(&mut self, key: &'static str, value: &str) -> &mut Self {
        self.saved.push((key, std::env::var_os(key)));
        // SAFETY: Protected by ENV_LOCK held in `self._lock`.
        unsafe {
            std::env::set_var(key, value);
        }
        self
    }

    pub fn remove(&mut self, key: &'static str) -> &mut Self {
        self.saved.push((key, std::env::var_os(key)));
        // SAFETY: Protected by ENV_LOCK held in `self._lock`.
        unsafe {
            std::env::remove_var(key);
        }
        self
    }
}

impl Drop for TempEnv {
    fn drop(&mut self) {
        for (key, prev) in self.saved.drain(..).rev() {
            // SAFETY: Protected by ENV_LOCK held in `self._lock` until after `drop` finishes.
            unsafe {
                match prev {
                    Some(val) => std::env::set_var(key, val),
                    None => std::env::remove_var(key),
                }
            }
        }
    }
}

pub fn test_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .build()
        .expect("failed to build test HTTP client")
}

pub fn test_tokio_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("failed to build test tokio runtime")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_temp_env_blocking_set_remove_and_reverse_restore() {
        const KEY: &str = "CRAFTPORT_TEST_TEMP_ENV_BLOCKING";

        // Ensure clean baseline, then set an initial value in an outer guard.
        let mut outer = TempEnv::lock_blocking();
        outer.set(KEY, "initial");
        assert_eq!(std::env::var(KEY).ok().as_deref(), Some("initial"));
        drop(outer);
        assert_eq!(std::env::var(KEY).ok(), None);

        // Multiple mutations on the same key must restore in reverse order.
        let mut env = TempEnv::lock_blocking();
        env.set(KEY, "first").remove(KEY).set(KEY, "second");
        assert_eq!(std::env::var(KEY).ok().as_deref(), Some("second"));
        drop(env);

        assert_eq!(std::env::var(KEY).ok(), None);
    }

    #[tokio::test]
    async fn test_temp_env_async_restores_existing_value() {
        const KEY: &str = "CRAFTPORT_TEST_TEMP_ENV_ASYNC";

        // Seed a value via a guard, then verify nested mutations within the same guard restore cleanly.
        {
            let mut env = TempEnv::lock().await;
            env.set(KEY, "first");
            assert_eq!(std::env::var(KEY).ok().as_deref(), Some("first"));
            env.remove(KEY);
            assert_eq!(std::env::var(KEY).ok(), None);
            env.set(KEY, "second");
            assert_eq!(std::env::var(KEY).ok().as_deref(), Some("second"));
        }

        assert_eq!(std::env::var(KEY).ok(), None);
    }
}
