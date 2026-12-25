// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::{
    io::IsTerminal,
    sync::atomic::{AtomicBool, Ordering},
};

use craftport_common::http::{build_bulk_client, build_client};
use craftport_core::{LauncherConfig, LauncherDirs};

pub mod interactive;
pub mod launch;

pub struct CliContext {
    pub dirs: LauncherDirs,
    pub config: LauncherConfig,
    pub client: reqwest::Client,
    pub bulk_client: reqwest::Client,
    pub interactive: bool,
    intro_shown: AtomicBool,
}

impl CliContext {
    pub fn new(dirs: LauncherDirs, config: LauncherConfig, non_interactive: bool) -> Self {
        let interactive =
            !non_interactive && std::io::stdin().is_terminal() && std::io::stderr().is_terminal();

        Self {
            dirs,
            config,
            client: build_client(),
            bulk_client: build_bulk_client(),
            interactive,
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

    pub fn has_intro(&self) -> bool {
        self.intro_shown.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn mock_dirs() -> LauncherDirs {
        LauncherDirs::with_paths(
            PathBuf::from("/mock/config"),
            PathBuf::from("/mock/data"),
            PathBuf::from("/mock/cache"),
        )
    }

    #[test]
    fn test_cli_context_non_interactive_and_prompt_state() {
        let ctx = CliContext::new(mock_dirs(), LauncherConfig::default(), true);
        assert!(!ctx.interactive);
        assert!(!ctx.has_intro());

        // Calling outro helpers before any prompt is open should be a no-op.
        ctx.finish_outro("done")
            .expect("finish_outro without open prompt should succeed");
        ctx.cancel_outro("cancelled")
            .expect("cancel_outro without open prompt should succeed");
        assert!(!ctx.has_intro());

        ctx.mark_prompt_open();
        assert!(ctx.has_intro());
    }
}
