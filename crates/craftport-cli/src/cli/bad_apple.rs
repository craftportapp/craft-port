// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use clap::Args;

#[derive(Debug, Args)]
pub struct BadAppleArgs {
    /// Path to a .ba1b animation file
    pub path: std::path::PathBuf,
}
