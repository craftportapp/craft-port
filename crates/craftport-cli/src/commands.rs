// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::io::IsTerminal;

use craftport_common::http::{build_bulk_client, build_client};
use craftport_core::{LauncherConfig, LauncherDirs};

pub mod launch;

pub struct CliContext {
    pub dirs: LauncherDirs,
    pub config: LauncherConfig,
    pub client: reqwest::Client,
    pub bulk_client: reqwest::Client,
    pub interactive: bool,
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
        }
    }
}
