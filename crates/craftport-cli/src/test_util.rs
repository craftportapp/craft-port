// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use craftport_core::{LauncherConfig, test_util::mock_dirs};

use crate::commands::CliContext;

pub fn non_interactive_ctx() -> CliContext {
    CliContext::new(mock_dirs(), LauncherConfig::default(), true, true)
}
