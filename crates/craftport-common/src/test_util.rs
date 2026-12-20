// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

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
