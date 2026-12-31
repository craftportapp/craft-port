// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Do not apply colors directly in individual commands; handle I/O through `ctx`
//! or use the components in the `ui` module instead.
//! Do not print errors directly in commands; propagate them upward via error handling.

use std::{
    io::IsTerminal,
    sync::atomic::{AtomicBool, Ordering},
};

use craftport_common::http::{build_bulk_client, build_client};
use craftport_core::{LauncherConfig, LauncherDirs};
use indicatif::ProgressBar;
use serde::Serialize;

use crate::ui;

pub mod account;
pub mod bad_apple;
pub mod instance;
pub mod interactive;
pub mod launch;

pub struct CliContext {
    pub dirs: LauncherDirs,
    pub config: LauncherConfig,
    pub client: reqwest::Client,
    pub bulk_client: reqwest::Client,
    pub interactive: bool,
    pub json: bool,
    intro_shown: AtomicBool,
}

impl CliContext {
    pub fn new(
        dirs: LauncherDirs,
        config: LauncherConfig,
        non_interactive: bool,
        json: bool,
    ) -> Self {
        let interactive = !json
            && !non_interactive
            && std::io::stdin().is_terminal()
            && std::io::stderr().is_terminal();

        Self {
            dirs,
            config,
            client: build_client(),
            bulk_client: build_bulk_client(),
            interactive,
            json,
            intro_shown: AtomicBool::new(false),
        }
    }

    pub fn mark_prompt_open(&self) {
        self.intro_shown.store(true, Ordering::Relaxed);
    }

    pub fn finish_outro(&self, msg: impl std::fmt::Display) -> std::io::Result<()> {
        if self.intro_shown.swap(false, Ordering::Relaxed) {
            cliclack::outro(msg)?;
        }
        Ok(())
    }

    pub fn cancel_outro(&self, msg: impl std::fmt::Display) -> std::io::Result<()> {
        if self.intro_shown.swap(false, Ordering::Relaxed) {
            cliclack::outro_cancel(msg)?;
        }
        Ok(())
    }

    pub fn close_prompt(&self) {
        if self.intro_shown.swap(false, Ordering::Relaxed) {
            let _ = cliclack::outro("");
        }
    }

    pub fn has_intro(&self) -> bool {
        self.intro_shown.load(Ordering::Relaxed)
    }

    /// Creates a spinner with the given message, or a hidden one in JSON mode.
    pub fn spinner(&self, msg: impl Into<String>) -> ProgressBar {
        if self.json {
            ProgressBar::hidden()
        } else {
            self.close_prompt();
            ui::new_spinner(msg)
        }
    }

    /// Prints a `key: value` pair only in non-JSON mode.
    pub fn print_kv(&self, label: &str, value: &str, detail: Option<&str>) {
        if !self.json {
            self.close_prompt();
            ui::write_stderr(&ui::format_kv(label, value, detail));
        }
    }

    /// Prints a success (ok) message only in non-JSON mode.
    pub fn print_ok(&self, msg: &str) {
        if !self.json {
            self.close_prompt();
            ui::write_stderr(&ui::format_ok(msg));
        }
    }

    /// Prints a warning message only in non-JSON mode.
    pub fn print_warn(&self, msg: &str) {
        if !self.json {
            self.close_prompt();
            ui::write_stderr(&ui::format_warn(msg));
        }
    }

    pub fn output<T: Serialize>(
        &self,
        value: &T,
        human: impl FnOnce() -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        if self.json {
            let json = serde_json::to_string_pretty(value)?;
            ui::write_stdout(&json)
        } else {
            human()
        }
    }

    pub fn write_stdout(&self, text: &str) -> anyhow::Result<()> {
        if !self.json {
            self.close_prompt();
        }
        ui::write_stdout(text)
    }

    pub fn write_stderr(&self, text: &str) {
        // All stderr output on ctx is meant for humans.
        if !self.json {
            self.close_prompt();
            ui::write_stderr(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::non_interactive_ctx;
    use craftport_core::test_util::mock_dirs;

    #[test]
    fn test_cli_context_non_interactive_and_prompt_state() {
        let ctx = CliContext::new(mock_dirs(), LauncherConfig::default(), true, false);
        assert!(!ctx.interactive);
        assert!(!ctx.json);
        assert!(!ctx.has_intro());

        // Calling outro helpers before any prompt is open should be a no-op.
        ctx.finish_outro("done")
            .expect("finish_outro without open prompt should succeed");
        ctx.cancel_outro("cancelled")
            .expect("cancel_outro without open prompt should succeed");
        assert!(!ctx.has_intro());

        ctx.mark_prompt_open();
        assert!(ctx.has_intro());

        // Enabling JSON output implies non-interactive mode even when non_interactive is false.
        let json_ctx = CliContext::new(mock_dirs(), LauncherConfig::default(), false, true);
        assert!(!json_ctx.interactive);
        assert!(json_ctx.json);
        assert!(!json_ctx.has_intro());

        let helper_ctx = non_interactive_ctx();
        assert!(!helper_ctx.interactive);
        assert!(helper_ctx.json);
        assert!(!helper_ctx.has_intro());
    }

    #[test]
    fn test_cli_context_prompt_close_and_json_mode_helpers() {
        const ENV_VAR: &str = "CRAFTPORT_CLI_CTX_HELPERS_TEST_MODE";
        match std::env::var(ENV_VAR).ok().as_deref() {
            Some("json") => {
                let ctx = CliContext::new(mock_dirs(), LauncherConfig::default(), true, true);

                let pb = ctx.spinner("Hidden spinner");
                assert!(pb.is_hidden(), "spinner must be hidden in JSON mode");
                pb.finish_and_clear();

                // Human stderr helpers must stay silent in JSON mode.
                ctx.print_kv("Key", "Value", Some("detail"));
                ctx.print_ok("OK message");
                ctx.print_warn("Warning message");
                ctx.write_stderr("Direct stderr message");

                let payload = serde_json::json!({ "ok": true, "count": 2 });
                let mut human_called = false;
                ctx.output(&payload, || {
                    human_called = true;
                    Ok(())
                })
                .expect("JSON output should succeed");
                assert!(!human_called, "human closure must not run in JSON mode");
                return;
            }
            Some("human") => {
                let ctx = CliContext::new(mock_dirs(), LauncherConfig::default(), true, false);
                ctx.mark_prompt_open();
                assert!(ctx.has_intro());
                ctx.close_prompt();
                assert!(!ctx.has_intro());

                ctx.mark_prompt_open();
                let pb = ctx.spinner("Working...");
                assert!(
                    !ctx.has_intro(),
                    "spinner in human mode should close any open prompt"
                );
                pb.finish_and_clear();

                let payload = serde_json::json!({ "ignored": true });
                let mut human_called = false;
                ctx.output(&payload, || {
                    human_called = true;
                    ctx.print_ok("Human output marker");
                    Ok(())
                })
                .expect("human output should succeed");
                assert!(human_called, "human closure must run in non-JSON mode");
                return;
            }
            Some(other) => panic!("unexpected {ENV_VAR} value: {other}"),
            None => {}
        }

        let json_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            "commands::tests::test_cli_context_prompt_close_and_json_mode_helpers",
            ENV_VAR,
            &[(ENV_VAR, "json")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let json_stderr = String::from_utf8_lossy(&json_out.stderr);
        assert!(
            json_stderr.trim().is_empty(),
            "JSON mode helpers should not write to stderr, got:\n{json_stderr}"
        );
        let json_stdout = String::from_utf8_lossy(&json_out.stdout);
        assert!(
            json_stdout.contains("\"ok\": true") && json_stdout.contains("\"count\": 2"),
            "expected pretty JSON on stdout, got:\n{json_stdout}"
        );

        let human_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            "commands::tests::test_cli_context_prompt_close_and_json_mode_helpers",
            ENV_VAR,
            &[(ENV_VAR, "human")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let human_stderr = String::from_utf8_lossy(&human_out.stderr);
        assert!(
            human_stderr.contains("Human output marker"),
            "expected human output on stderr, got:\n{human_stderr}"
        );
        let human_stdout = String::from_utf8_lossy(&human_out.stdout);
        assert!(
            !human_stdout.contains("\"ignored\""),
            "human mode should not emit JSON payload to stdout, got:\n{human_stdout}"
        );
    }
}
