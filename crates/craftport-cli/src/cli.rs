// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use clap::{Args, Parser, Subcommand, ValueEnum};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
pub enum ColorChoice {
    #[default]
    Auto,
    Always,
    Never,
}

impl ColorChoice {
    pub fn apply(self) {
        match self {
            Self::Always => {
                owo_colors::set_override(true);
            }
            Self::Never => {
                owo_colors::set_override(false);
            }
            Self::Auto => {
                // Avoid leftovers
                owo_colors::unset_override();
            }
        }
    }
}

#[derive(Parser)]
#[command(version)]
pub struct Cli {
    /// Enable verbose diagnostic logs on stderr
    #[arg(short, long, global = true)]
    pub verbose: bool,

    /// Disable interactive prompts (fail if required arguments are missing)
    #[arg(long, global = true)]
    pub non_interactive: bool,

    /// Control colored terminal output
    #[arg(long, value_enum, default_value_t = ColorChoice::Auto, global = true)]
    pub color: ColorChoice,

    #[command(subcommand)]
    pub command: Option<Commands>,

    /// D-Bus activation flag (hidden from --help)
    #[arg(long = "gapplication-service", hide = true)]
    pub gapplication_service: bool,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Launch a Minecraft instance
    Launch(LaunchArgs),
    /// Open the interactive terminal menu
    #[command(visible_alias = "i")]
    Interactive,
}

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
