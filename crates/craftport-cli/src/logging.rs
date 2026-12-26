// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::Path;

use tracing_appender::{
    non_blocking::WorkerGuard,
    rolling::{RollingFileAppender, Rotation},
};
use tracing_subscriber::{EnvFilter, fmt, layer::SubscriberExt, util::SubscriberInitExt};

use crate::cli::ColorChoice;

pub fn init_logging(logs_dir: &Path, color: ColorChoice, verbose: bool) -> Option<WorkerGuard> {
    let mut filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));

    for directive in ["reqwest=warn", "hyper=warn"] {
        if let Ok(parsed) = directive.parse() {
            filter = filter.add_directive(parsed);
        }
    }

    let use_ansi = match color {
        ColorChoice::Always => true,
        ColorChoice::Never => false,
        ColorChoice::Auto => console::colors_enabled_stderr(),
    };

    let stderr_layer = verbose.then(|| {
        fmt::layer()
            .with_writer(std::io::stderr)
            .with_ansi(use_ansi)
    });

    let file_appender = std::fs::create_dir_all(logs_dir)
        .map_err(|err| err.to_string())
        .and_then(|()| {
            RollingFileAppender::builder()
                .rotation(Rotation::DAILY)
                .filename_prefix("craft-port")
                .filename_suffix("log")
                .max_log_files(7)
                .build(logs_dir)
                .map_err(|err| err.to_string())
        });

    let (file_layer, guard) = match file_appender {
        Ok(appender) => {
            let (non_blocking, guard) = tracing_appender::non_blocking(appender);
            let layer = fmt::layer().with_ansi(false).with_writer(non_blocking);
            (Some(layer), Some(guard))
        }
        Err(err) => {
            eprintln!("Failed to initialize file logging: {err}");
            (None, None)
        }
    };

    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(stderr_layer)
        .with(file_layer)
        .try_init();

    guard
}

#[cfg(test)]
mod tests {
    use crate::cli::ColorChoice;

    use super::init_logging;
    use craftport_common::fs::TempDirGuard;

    /// Runs a logging test in an isolated single-test subprocess so global
    /// tracing subscriber initialization cannot interfere across tests.
    fn run_in_isolated_subprocess(test_name: &str, env_var: &str) -> Option<std::process::Output> {
        run_in_isolated_subprocess_with_env(test_name, env_var, &[])
    }

    fn run_in_isolated_subprocess_with_env(
        test_name: &str,
        env_var: &str,
        extra_env: &[(&str, &str)],
    ) -> Option<std::process::Output> {
        if std::env::var_os(env_var).is_some() {
            return None;
        }

        let exe = std::env::current_exe().expect("failed to resolve current test executable");
        let mut cmd = std::process::Command::new(exe);
        cmd.env(env_var, "1")
            .env_remove("RUST_LOG")
            .env_remove("NO_COLOR")
            .env_remove("CLICOLOR")
            .env_remove("CLICOLOR_FORCE")
            .env_remove("FORCE_COLOR");
        for &(key, val) in extra_env {
            cmd.env(key, val);
        }
        let output = cmd
            .args(["--exact", test_name, "--test-threads=1", "--nocapture"])
            .output()
            .expect("failed to spawn isolated logging test subprocess");

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "isolated logging test subprocess failed (status: {:?}):\nstdout:\n{stdout}\nstderr:\n{stderr}",
            output.status,
        );
        assert!(
            stdout.contains("1 passed;"),
            "expected isolated subprocess to execute '{test_name}', got stdout:\n{stdout}"
        );

        Some(output)
    }

    #[test]
    fn test_init_logging_quiet_writes_plain_log_file_without_stderr() {
        if let Some(output) = run_in_isolated_subprocess(
            "logging::tests::test_init_logging_quiet_writes_plain_log_file_without_stderr",
            "CRAFTPORT_CLI_LOGGING_QUIET_TEST_CHILD",
        ) {
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !stderr.contains("CLI quiet log marker"),
                "non-verbose logging should not emit info records to stderr, got:\n{stderr}"
            );
            return;
        }

        let temp = TempDirGuard::create_in_temp("cli_init_logging_quiet")
            .expect("failed to create temp test dir");
        let logs_dir = temp.path().join("nested").join("logs");
        assert!(!logs_dir.exists());

        let guard = init_logging(&logs_dir, ColorChoice::Auto, false);
        assert!(guard.is_some(), "file logging guard should be returned");
        assert!(logs_dir.is_dir(), "logs directory should be created");

        tracing::info!("CLI quiet log marker");
        drop(guard);

        let log_files: Vec<_> = std::fs::read_dir(&logs_dir)
            .expect("failed to read logs directory")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("craft-port.") && name.ends_with(".log"))
            })
            .collect();

        assert_eq!(
            log_files.len(),
            1,
            "expected exactly one log file in {}, found: {:?}",
            logs_dir.display(),
            log_files
        );

        let content =
            std::fs::read_to_string(&log_files[0]).expect("failed to read generated log file");
        assert!(
            content.contains("CLI quiet log marker"),
            "expected log message in file, got:\n{content}"
        );
        assert!(
            !content.contains('\x1b'),
            "log file output should not contain ANSI escape codes, got:\n{content}"
        );
    }

    #[test]
    fn test_init_logging_verbose_writes_stderr_and_allows_reinit() {
        if let Some(output) = run_in_isolated_subprocess(
            "logging::tests::test_init_logging_verbose_writes_stderr_and_allows_reinit",
            "CRAFTPORT_CLI_LOGGING_VERBOSE_TEST_CHILD",
        ) {
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                stderr.contains("CLI verbose log marker"),
                "verbose logging should emit info records to stderr, got:\n{stderr}"
            );
            return;
        }

        let temp = TempDirGuard::create_in_temp("cli_init_logging_verbose")
            .expect("failed to create temp test dir");
        let logs_dir = temp.path().join("logs");

        let guard = init_logging(&logs_dir, ColorChoice::Auto, true);
        assert!(guard.is_some());

        // Calling init_logging again must not panic because try_init is used.
        let second_guard = init_logging(&logs_dir, ColorChoice::Auto, true);
        assert!(second_guard.is_some());

        tracing::info!("CLI verbose log marker");
        drop(second_guard);
        drop(guard);
    }

    #[test]
    fn test_init_logging_falls_back_when_logs_dir_is_blocked() {
        if let Some(output) = run_in_isolated_subprocess(
            "logging::tests::test_init_logging_falls_back_when_logs_dir_is_blocked",
            "CRAFTPORT_CLI_LOGGING_FALLBACK_TEST_CHILD",
        ) {
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                stderr.contains("Failed to initialize file logging:"),
                "expected fallback error on stderr, got:\n{stderr}"
            );
            assert!(
                stderr.contains("CLI fallback stderr marker"),
                "verbose stderr logging should remain functional, got:\n{stderr}"
            );
            return;
        }

        let temp = TempDirGuard::create_in_temp("cli_init_logging_fallback")
            .expect("failed to create temp test dir");
        let blocking_file = temp.path().join("not_a_dir");
        std::fs::write(&blocking_file, b"occupied").expect("failed to write blocking file");

        let guard = init_logging(&blocking_file, ColorChoice::Auto, true);
        assert!(
            guard.is_none(),
            "file logging guard should be None when logs_dir cannot be created"
        );

        tracing::info!("CLI fallback stderr marker");
    }

    #[test]
    fn test_init_logging_verbose_color_always_emits_ansi_only_on_stderr() {
        if let Some(output) = run_in_isolated_subprocess_with_env(
            "logging::tests::test_init_logging_verbose_color_always_emits_ansi_only_on_stderr",
            "CRAFTPORT_CLI_LOGGING_COLOR_ALWAYS_TEST_CHILD",
            &[("NO_COLOR", "1")],
        ) {
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                stderr.contains("CLI color always log marker"),
                "verbose logging should emit info records to stderr, got:\n{stderr}"
            );
            assert!(
                stderr.contains("\x1b["),
                "ColorChoice::Always should emit ANSI escape codes on stderr, got:\n{stderr}"
            );
            return;
        }

        let temp = TempDirGuard::create_in_temp("cli_init_logging_color_always")
            .expect("failed to create temp test dir");
        let logs_dir = temp.path().join("logs");

        let guard = init_logging(&logs_dir, ColorChoice::Always, true);
        assert!(guard.is_some());

        tracing::info!("CLI color always log marker");
        drop(guard);

        let log_files: Vec<_> = std::fs::read_dir(&logs_dir)
            .expect("failed to read logs directory")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("craft-port.") && name.ends_with(".log"))
            })
            .collect();

        assert_eq!(log_files.len(), 1);
        let content =
            std::fs::read_to_string(&log_files[0]).expect("failed to read generated log file");
        assert!(
            content.contains("CLI color always log marker"),
            "expected log message in file, got:\n{content}"
        );
        assert!(
            !content.contains('\x1b'),
            "log file output must never contain ANSI escape codes, got:\n{content}"
        );
    }

    #[test]
    fn test_init_logging_verbose_color_never_disables_ansi_on_stderr() {
        if let Some(output) = run_in_isolated_subprocess_with_env(
            "logging::tests::test_init_logging_verbose_color_never_disables_ansi_on_stderr",
            "CRAFTPORT_CLI_LOGGING_COLOR_NEVER_TEST_CHILD",
            &[("CLICOLOR_FORCE", "1")],
        ) {
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                stderr.contains("CLI color never log marker"),
                "verbose logging should emit info records to stderr, got:\n{stderr}"
            );
            assert!(
                !stderr.contains('\x1b'),
                "ColorChoice::Never must not emit ANSI escape codes on stderr, got:\n{stderr}"
            );
            return;
        }

        let temp = TempDirGuard::create_in_temp("cli_init_logging_color_never")
            .expect("failed to create temp test dir");
        let logs_dir = temp.path().join("logs");

        let guard = init_logging(&logs_dir, ColorChoice::Never, true);
        assert!(guard.is_some());

        tracing::info!("CLI color never log marker");
        drop(guard);
    }

    #[test]
    fn test_init_logging_verbose_color_auto_respects_non_tty_stderr() {
        if let Some(output) = run_in_isolated_subprocess_with_env(
            "logging::tests::test_init_logging_verbose_color_auto_respects_non_tty_stderr",
            "CRAFTPORT_CLI_LOGGING_COLOR_AUTO_TEST_CHILD",
            &[],
        ) {
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                stderr.contains("CLI color auto log marker"),
                "verbose logging should emit info records to stderr, got:\n{stderr}"
            );
            assert!(
                !stderr.contains('\x1b'),
                "ColorChoice::Auto should disable ANSI escape codes on non-TTY stderr, got:\n{stderr}"
            );
            return;
        }

        let temp = TempDirGuard::create_in_temp("cli_init_logging_color_auto")
            .expect("failed to create temp test dir");
        let logs_dir = temp.path().join("logs");

        let guard = init_logging(&logs_dir, ColorChoice::Auto, true);
        assert!(guard.is_some());

        tracing::info!("CLI color auto log marker");
        drop(guard);
    }
}
