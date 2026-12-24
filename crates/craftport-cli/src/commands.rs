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
