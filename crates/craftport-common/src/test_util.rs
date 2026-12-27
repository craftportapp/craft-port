// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::{io::Write, path::Path, time::SystemTime};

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

/// Runs `test_name` in an isolated single-threaded subprocess unless `guard_env` is already set.
/// Environment variables are applied in order: `remove_env`, then `guard_env = "1"`,
/// then `set_env`, so callers can override `guard_env` with a custom sentinel value.
pub fn run_in_isolated_subprocess_with_env(
    test_name: &str,
    guard_env: &str,
    set_env: &[(&str, &str)],
    remove_env: &[&str],
) -> Option<std::process::Output> {
    if std::env::var_os(guard_env).is_some() {
        return None;
    }

    let exe = std::env::current_exe().expect("failed to resolve current test executable");
    let mut cmd = std::process::Command::new(exe);

    for &key in remove_env {
        cmd.env_remove(key);
    }
    cmd.env(guard_env, "1");
    for &(key, val) in set_env {
        cmd.env(key, val);
    }

    let output = cmd
        .args(["--exact", test_name, "--test-threads=1", "--nocapture"])
        .output()
        .expect("failed to spawn isolated test subprocess");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "isolated test subprocess failed (status: {:?}):\nstdout:\n{stdout}\nstderr:\n{stderr}",
        output.status,
    );
    assert!(
        stdout.contains("1 passed;"),
        "expected isolated subprocess to execute '{test_name}', got stdout:\n{stdout}",
    );

    Some(output)
}

/// Isolates a GTK test in a single-threaded subprocess guarded by `GTK_LOCK` so concurrent
/// `gtk::init()` calls across libtest threads cannot collide on the same Xvfb display.
pub fn run_in_gtk_subprocess_with_env(
    test_name: &str,
    guard_env: &str,
    set_env: &[(&str, &str)],
    remove_env: &[&str],
) -> bool {
    if std::env::var_os(guard_env).is_some() {
        return false;
    }
    let _gtk_lock = GTK_LOCK.lock();

    run_in_isolated_subprocess_with_env(test_name, guard_env, set_env, remove_env).is_some()
}

pub fn run_in_gtk_subprocess(test_name: &str, guard_env: &str) -> bool {
    run_in_gtk_subprocess_with_env(test_name, guard_env, &[], &[])
}

pub fn run_in_isolated_subprocess(
    test_name: &str,
    guard_env: &str,
) -> Option<std::process::Output> {
    run_in_isolated_subprocess_with_env(test_name, guard_env, &[], &[])
}

pub fn write_bytes(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("failed to create parent directory");
    }
    std::fs::write(path, bytes).expect("failed to write test file");
}

pub fn write_file_with_mtime(path: &Path, content: &[u8], mtime: SystemTime) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("failed to create parent directory");
    }
    let mut file = std::fs::File::create(path).expect("failed to create test file");
    file.write_all(content).expect("failed to write test file");
    file.set_modified(mtime).expect("failed to set file mtime");
}

pub fn strip_bidi_isolates(s: &str) -> String {
    s.chars()
        .filter(|&c| c != '\u{2068}' && c != '\u{2069}')
        .collect()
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
