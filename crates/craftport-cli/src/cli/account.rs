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

#[cfg(test)]
mod tests {
    use clap::Parser;

    use crate::cli::{Cli, Commands};

    use super::*;

    #[test]
    fn test_cli_account_list_subcommand_and_aliases() {
        let default_list = Cli::try_parse_from(["craft-port-cli", "account", "list"])
            .expect("account list should parse");
        match default_list.command {
            Some(Commands::Account(AccountArgs {
                command: AccountCommand::List(args),
            })) => assert!(!args.quiet),
            other => panic!("expected Account::List, got {other:?}"),
        }

        let alias_short = Cli::try_parse_from(["craft-port-cli", "acc", "ls", "-q"])
            .expect("acc ls -q should parse");
        match alias_short.command {
            Some(Commands::Account(AccountArgs {
                command: AccountCommand::List(args),
            })) => assert!(args.quiet),
            other => panic!("expected Account::List, got {other:?}"),
        }

        let quiet_long = Cli::try_parse_from(["craft-port-cli", "account", "list", "--quiet"])
            .expect("account list --quiet should parse");
        match quiet_long.command {
            Some(Commands::Account(AccountArgs {
                command: AccountCommand::List(args),
            })) => assert!(args.quiet),
            other => panic!("expected Account::List, got {other:?}"),
        }
    }

    #[test]
    fn test_cli_account_info_active_and_delete_subcommands() {
        let info_default = Cli::try_parse_from(["craft-port-cli", "account", "info"])
            .expect("account info should parse");
        match info_default.command {
            Some(Commands::Account(AccountArgs {
                command: AccountCommand::Info(args),
            })) => assert!(args.account.is_none()),
            other => panic!("expected Account::Info, got {other:?}"),
        }

        let info_alias = Cli::try_parse_from(["craft-port-cli", "acc", "show", "Steve"])
            .expect("acc show should parse");
        match info_alias.command {
            Some(Commands::Account(AccountArgs {
                command: AccountCommand::Info(args),
            })) => assert_eq!(args.account.as_deref(), Some("Steve")),
            other => panic!("expected Account::Info, got {other:?}"),
        }

        let active_query = Cli::try_parse_from(["craft-port-cli", "account", "active"])
            .expect("account active should parse");
        match active_query.command {
            Some(Commands::Account(AccountArgs {
                command: AccountCommand::Active(args),
            })) => assert!(args.account.is_none()),
            other => panic!("expected Account::Active, got {other:?}"),
        }

        let active_set = Cli::try_parse_from(["craft-port-cli", "acc", "active", "Alex"])
            .expect("acc active with account should parse");
        match active_set.command {
            Some(Commands::Account(AccountArgs {
                command: AccountCommand::Active(args),
            })) => assert_eq!(args.account.as_deref(), Some("Alex")),
            other => panic!("expected Account::Active, got {other:?}"),
        }

        let delete_default = Cli::try_parse_from(["craft-port-cli", "account", "delete"])
            .expect("account delete should parse");
        match delete_default.command {
            Some(Commands::Account(AccountArgs {
                command: AccountCommand::Delete(args),
            })) => {
                assert!(args.account.is_none());
                assert!(!args.yes);
            }
            other => panic!("expected Account::Delete, got {other:?}"),
        }

        let delete_alias = Cli::try_parse_from(["craft-port-cli", "acc", "rm", "Steve", "-y"])
            .expect("acc rm -y should parse");
        match delete_alias.command {
            Some(Commands::Account(AccountArgs {
                command: AccountCommand::Delete(args),
            })) => {
                assert_eq!(args.account.as_deref(), Some("Steve"));
                assert!(args.yes);
            }
            other => panic!("expected Account::Delete, got {other:?}"),
        }

        let delete_long =
            Cli::try_parse_from(["craft-port-cli", "account", "delete", "Alex", "--yes"])
                .expect("account delete --yes should parse");
        match delete_long.command {
            Some(Commands::Account(AccountArgs {
                command: AccountCommand::Delete(args),
            })) => {
                assert_eq!(args.account.as_deref(), Some("Alex"));
                assert!(args.yes);
            }
            other => panic!("expected Account::Delete, got {other:?}"),
        }
    }

    #[test]
    fn test_cli_account_add_and_login_subcommands() {
        let bare_add = Cli::try_parse_from(["craft-port-cli", "account", "add"])
            .expect("bare account add should parse");
        match bare_add.command {
            Some(Commands::Account(AccountArgs {
                command: AccountCommand::Add(args),
            })) => assert!(args.command.is_none()),
            other => panic!("expected Account::Add(None), got {other:?}"),
        }

        let bare_login = Cli::try_parse_from(["craft-port-cli", "acc", "login"])
            .expect("bare acc login should parse");
        match bare_login.command {
            Some(Commands::Account(AccountArgs {
                command: AccountCommand::Add(args),
            })) => assert!(args.command.is_none()),
            other => panic!("expected Account::Add(None), got {other:?}"),
        }

        let ms_default = Cli::try_parse_from(["craft-port-cli", "account", "add", "microsoft"])
            .expect("account add microsoft should parse");
        match ms_default.command {
            Some(Commands::Account(AccountArgs {
                command:
                    AccountCommand::Add(AddArgs {
                        command: Some(AddCommand::Microsoft(args)),
                    }),
            })) => assert!(!args.no_browser),
            other => panic!("expected Account::Add(Microsoft), got {other:?}"),
        }

        let ms_alias =
            Cli::try_parse_from(["craft-port-cli", "acc", "login", "ms", "--no-browser"])
                .expect("acc login ms --no-browser should parse");
        match ms_alias.command {
            Some(Commands::Account(AccountArgs {
                command:
                    AccountCommand::Add(AddArgs {
                        command: Some(AddCommand::Microsoft(args)),
                    }),
            })) => assert!(args.no_browser),
            other => panic!("expected Account::Add(Microsoft), got {other:?}"),
        }

        let offline_empty = Cli::try_parse_from(["craft-port-cli", "account", "add", "offline"])
            .expect("account add offline without username should parse");
        match offline_empty.command {
            Some(Commands::Account(AccountArgs {
                command:
                    AccountCommand::Add(AddArgs {
                        command: Some(AddCommand::Offline(args)),
                    }),
            })) => assert!(args.username.is_none()),
            other => panic!("expected Account::Add(Offline), got {other:?}"),
        }

        let offline_with_name =
            Cli::try_parse_from(["craft-port-cli", "acc", "login", "offline", "Steve"])
                .expect("acc login offline Steve should parse");
        match offline_with_name.command {
            Some(Commands::Account(AccountArgs {
                command:
                    AccountCommand::Add(AddArgs {
                        command: Some(AddCommand::Offline(args)),
                    }),
            })) => assert_eq!(args.username.as_deref(), Some("Steve")),
            other => panic!("expected Account::Add(Offline), got {other:?}"),
        }
    }
}
