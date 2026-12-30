// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use clap::{Args, Subcommand};

#[derive(Debug, Args)]
pub struct AccountArgs {
    #[command(subcommand)]
    pub command: AccountCommand,
}

#[derive(Debug, Subcommand)]
pub enum AccountCommand {
    /// List all accounts
    #[command(visible_alias = "ls")]
    List(ListArgs),
    /// Add or log in to an account
    #[command(visible_alias = "login")]
    Add(AddArgs),
    /// Show detailed information about an account
    #[command(visible_alias = "show")]
    Info(InfoArgs),
    /// Delete an account
    #[command(visible_alias = "rm")]
    Delete(DeleteArgs),
    /// Show or switch the active account
    Active(ActiveArgs),
}

#[derive(Debug, Args, Default)]
pub struct ListArgs {
    /// Print only account UUIDs, one per line
    #[arg(short, long)]
    pub quiet: bool,
}

#[derive(Debug, Args, Default)]
pub struct InfoArgs {
    /// Account username or UUID (prompts interactively if omitted)
    #[arg(value_name = "ACCOUNT")]
    pub account: Option<String>,
}

#[derive(Debug, Args, Default)]
pub struct DeleteArgs {
    /// Account username or UUID (prompts interactively if omitted)
    #[arg(value_name = "ACCOUNT")]
    pub account: Option<String>,

    /// Skip confirmation prompt (required in non-interactive mode)
    #[arg(short, long)]
    pub yes: bool,
}

#[derive(Debug, Args, Default)]
pub struct ActiveArgs {
    /// Account username or UUID to set as active (shows current active account if omitted)
    #[arg(value_name = "ACCOUNT")]
    pub account: Option<String>,
}

#[derive(Debug, Args, Default)]
pub struct AddArgs {
    #[command(subcommand)]
    pub command: Option<AddCommand>,
}

#[derive(Debug, Subcommand)]
pub enum AddCommand {
    /// Log in with a Microsoft account
    #[command(visible_alias = "ms")]
    Microsoft(MicrosoftAddArgs),
    /// Create a local offline account
    Offline(OfflineAddArgs),
}

#[derive(Debug, Args, Default)]
pub struct MicrosoftAddArgs {
    /// Print the login URL instead of opening a browser
    #[arg(long)]
    pub no_browser: bool,
}

#[derive(Debug, Args, Default)]
pub struct OfflineAddArgs {
    /// Username for the offline account (prompts interactively if omitted)
    #[arg(value_name = "USERNAME")]
    pub username: Option<String>,
}
