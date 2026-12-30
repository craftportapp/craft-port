// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use clap::Args;

#[derive(Debug, Args, Default)]
pub struct LaunchArgs {
    /// Instance ID or name (prompts interactively if omitted)
    #[arg(value_name = "INSTANCE")]
    pub instance: Option<String>,

    /// Account username or UUID (uses active account if omitted)
    #[arg(short, long, value_name = "ACCOUNT")]
    pub account: Option<String>,

    /// Allow falling back to an incompatible Java version without prompting
    #[arg(long)]
    pub allow_java_fallback: bool,

    /// Detach after spawning the game instead of waiting for it to exit
    #[arg(short, long)]
    pub detach: bool,

    /// Launch even if required manual modpack downloads are still missing
    #[arg(long)]
    pub bypass_manual: bool,
}
