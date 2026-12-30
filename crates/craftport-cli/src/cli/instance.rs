// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use clap::{Args, Subcommand, ValueEnum};
use craftport_core::{InstancesSortBy, SortOrder};
use serde::Serialize;

#[derive(Debug, Args)]
pub struct InstanceArgs {
    #[command(subcommand)]
    pub command: InstanceCommand,
}

#[derive(Debug, Subcommand)]
pub enum InstanceCommand {
    /// List all instances
    #[command(visible_alias = "ls")]
    List(ListArgs),
    /// Show detailed information about an instance
    #[command(visible_alias = "show")]
    Info(InfoArgs),
    /// Print the path to an instance directory or config file
    #[command(visible_alias = "dir")]
    Path(PathArgs),
    /// Rename an instance's display name
    Rename(RenameArgs),
    /// Delete an instance and its files
    #[command(visible_alias = "rm")]
    Delete(DeleteArgs),
    /// Show or switch the active instance
    Active(ActiveArgs),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SortByChoice {
    LastPlayed,
    Name,
    Created,
}

impl From<SortByChoice> for InstancesSortBy {
    fn from(value: SortByChoice) -> Self {
        match value {
            SortByChoice::Created => InstancesSortBy::Created,
            SortByChoice::LastPlayed => InstancesSortBy::LastPlayed,
            SortByChoice::Name => InstancesSortBy::Name,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SortOrderChoice {
    #[value(name = "asc", alias = "ascending")]
    Ascending,
    #[value(name = "desc", alias = "descending")]
    Descending,
}

impl From<SortOrderChoice> for SortOrder {
    fn from(value: SortOrderChoice) -> Self {
        match value {
            SortOrderChoice::Ascending => SortOrder::Ascending,
            SortOrderChoice::Descending => SortOrder::Descending,
        }
    }
}

#[derive(Debug, Args, Default)]
pub struct ListArgs {
    /// Sort instances by field (uses saved preference if omitted)
    #[arg(long, value_enum)]
    pub sort: Option<SortByChoice>,

    /// Sort direction (uses saved preference if omitted)
    #[arg(long, value_enum)]
    pub order: Option<SortOrderChoice>,

    /// Print only instance IDs, one per line
    #[arg(short, long)]
    pub quiet: bool,
}

#[derive(Debug, Args, Default)]
pub struct InfoArgs {
    /// Instance ID or name (prompts interactively if omitted)
    #[arg(value_name = "INSTANCE")]
    pub instance: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PathKind {
    #[default]
    Root,
    Saves,
    Mods,
    #[value(name = "resourcepacks", alias = "resource-packs")]
    Resourcepacks,
    #[value(name = "shaderpacks", alias = "shader-packs")]
    Shaderpacks,
    Schematics,
    Screenshots,
    Logs,
    Natives,
    Config,
}

#[derive(Debug, Args, Default)]
pub struct PathArgs {
    /// Instance ID or name (prompts interactively if omitted)
    #[arg(value_name = "INSTANCE")]
    pub instance: Option<String>,

    /// Target subdirectory or file within the instance
    #[arg(short, long, value_enum, default_value_t = PathKind::Root)]
    pub kind: PathKind,

    /// Create the target directory if it does not exist
    #[arg(long)]
    pub ensure: bool,
}

#[derive(Debug, Args, Default)]
pub struct RenameArgs {
    /// Instance ID or name (prompts interactively if omitted)
    #[arg(value_name = "INSTANCE")]
    pub instance: Option<String>,

    /// New display name for the instance (prompts interactively if omitted)
    #[arg(value_name = "NEW_NAME")]
    pub name: Option<String>,
}

#[derive(Debug, Args, Default)]
pub struct DeleteArgs {
    /// Instance ID or name (prompts interactively if omitted)
    #[arg(value_name = "INSTANCE")]
    pub instance: Option<String>,

    /// Skip confirmation prompt (required in non-interactive mode)
    #[arg(short, long)]
    pub yes: bool,
}

#[derive(Debug, Args, Default)]
pub struct ActiveArgs {
    /// Instance ID or name to set as active (shows current active instance if omitted)
    #[arg(value_name = "INSTANCE")]
    pub instance: Option<String>,
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use crate::cli::{Cli, Commands};

    use super::*;

    #[test]
    fn test_cli_instance_list_subcommand_and_aliases() {
        let cli = Cli::try_parse_from([
            "craft-port-cli",
            "instance",
            "list",
            "--sort",
            "name",
            "--order",
            "asc",
            "--quiet",
        ])
        .expect("instance list should parse");

        match cli.command {
            Some(Commands::Instance(InstanceArgs {
                command: InstanceCommand::List(args),
            })) => {
                assert_eq!(args.sort, Some(SortByChoice::Name));
                assert_eq!(args.order, Some(SortOrderChoice::Ascending));
                assert!(args.quiet);
            }
            other => panic!("expected Instance::List, got {other:?}"),
        }

        let alias = Cli::try_parse_from([
            "craft-port-cli",
            "inst",
            "ls",
            "--sort",
            "last-played",
            "--order",
            "descending",
            "-q",
        ])
        .expect("inst ls aliases should parse");

        match alias.command {
            Some(Commands::Instance(InstanceArgs {
                command: InstanceCommand::List(args),
            })) => {
                assert_eq!(args.sort, Some(SortByChoice::LastPlayed));
                assert_eq!(args.order, Some(SortOrderChoice::Descending));
                assert!(args.quiet);
            }
            other => panic!("expected Instance::List, got {other:?}"),
        }

        let ascending_alias = Cli::try_parse_from([
            "craft-port-cli",
            "instance",
            "list",
            "--sort",
            "created",
            "--order",
            "ascending",
        ])
        .expect("created + ascending should parse");
        match ascending_alias.command {
            Some(Commands::Instance(InstanceArgs {
                command: InstanceCommand::List(args),
            })) => {
                assert_eq!(args.sort, Some(SortByChoice::Created));
                assert_eq!(args.order, Some(SortOrderChoice::Ascending));
                assert!(!args.quiet);
            }
            other => panic!("expected Instance::List, got {other:?}"),
        }

        assert_eq!(
            InstancesSortBy::from(SortByChoice::LastPlayed),
            InstancesSortBy::LastPlayed
        );
        assert_eq!(
            InstancesSortBy::from(SortByChoice::Name),
            InstancesSortBy::Name
        );
        assert_eq!(
            InstancesSortBy::from(SortByChoice::Created),
            InstancesSortBy::Created
        );
        assert_eq!(
            SortOrder::from(SortOrderChoice::Ascending),
            SortOrder::Ascending
        );
        assert_eq!(
            SortOrder::from(SortOrderChoice::Descending),
            SortOrder::Descending
        );
    }

    #[test]
    fn test_cli_instance_info_and_active_subcommands() {
        let info_default =
            Cli::try_parse_from(["craft-port-cli", "instance", "info"]).expect("info should parse");
        match info_default.command {
            Some(Commands::Instance(InstanceArgs {
                command: InstanceCommand::Info(args),
            })) => assert!(args.instance.is_none()),
            other => panic!("expected Instance::Info, got {other:?}"),
        }

        let info_alias = Cli::try_parse_from(["craft-port-cli", "inst", "show", "my-pack"])
            .expect("show alias should parse");
        match info_alias.command {
            Some(Commands::Instance(InstanceArgs {
                command: InstanceCommand::Info(args),
            })) => assert_eq!(args.instance.as_deref(), Some("my-pack")),
            other => panic!("expected Instance::Info, got {other:?}"),
        }

        let active_query = Cli::try_parse_from(["craft-port-cli", "instance", "active"])
            .expect("active without arg should parse");
        match active_query.command {
            Some(Commands::Instance(InstanceArgs {
                command: InstanceCommand::Active(args),
            })) => assert!(args.instance.is_none()),
            other => panic!("expected Instance::Active, got {other:?}"),
        }

        let active_set = Cli::try_parse_from(["craft-port-cli", "instance", "active", "alpha"])
            .expect("active with arg should parse");
        match active_set.command {
            Some(Commands::Instance(InstanceArgs {
                command: InstanceCommand::Active(args),
            })) => assert_eq!(args.instance.as_deref(), Some("alpha")),
            other => panic!("expected Instance::Active, got {other:?}"),
        }
    }

    #[test]
    fn test_cli_instance_path_subcommand_kinds_and_flags() {
        let default_path = Cli::try_parse_from(["craft-port-cli", "instance", "path"])
            .expect("path with defaults should parse");
        match default_path.command {
            Some(Commands::Instance(InstanceArgs {
                command: InstanceCommand::Path(args),
            })) => {
                assert!(args.instance.is_none());
                assert_eq!(args.kind, PathKind::Root);
                assert!(!args.ensure);
            }
            other => panic!("expected Instance::Path, got {other:?}"),
        }

        let kind_cases = [
            ("root", PathKind::Root, "\"root\""),
            ("saves", PathKind::Saves, "\"saves\""),
            ("mods", PathKind::Mods, "\"mods\""),
            (
                "resourcepacks",
                PathKind::Resourcepacks,
                "\"resourcepacks\"",
            ),
            (
                "resource-packs",
                PathKind::Resourcepacks,
                "\"resourcepacks\"",
            ),
            ("shaderpacks", PathKind::Shaderpacks, "\"shaderpacks\""),
            ("shader-packs", PathKind::Shaderpacks, "\"shaderpacks\""),
            ("schematics", PathKind::Schematics, "\"schematics\""),
            ("screenshots", PathKind::Screenshots, "\"screenshots\""),
            ("logs", PathKind::Logs, "\"logs\""),
            ("natives", PathKind::Natives, "\"natives\""),
            ("config", PathKind::Config, "\"config\""),
        ];

        for (raw, expected_kind, expected_json) in kind_cases {
            let cli = Cli::try_parse_from([
                "craft-port-cli",
                "inst",
                "dir",
                "my-inst",
                "-k",
                raw,
                "--ensure",
            ])
            .unwrap_or_else(|err| panic!("--kind {raw} should parse: {err}"));

            match cli.command {
                Some(Commands::Instance(InstanceArgs {
                    command: InstanceCommand::Path(args),
                })) => {
                    assert_eq!(args.instance.as_deref(), Some("my-inst"));
                    assert_eq!(args.kind, expected_kind);
                    assert!(args.ensure);
                    assert_eq!(
                        serde_json::to_string(&args.kind).expect("PathKind should serialize"),
                        expected_json
                    );
                }
                other => panic!("expected Instance::Path, got {other:?}"),
            }
        }
    }

    #[test]
    fn test_cli_instance_rename_and_delete_subcommands() {
        let rename = Cli::try_parse_from([
            "craft-port-cli",
            "instance",
            "rename",
            "old-id",
            "New Display Name",
        ])
        .expect("rename should parse");
        match rename.command {
            Some(Commands::Instance(InstanceArgs {
                command: InstanceCommand::Rename(args),
            })) => {
                assert_eq!(args.instance.as_deref(), Some("old-id"));
                assert_eq!(args.name.as_deref(), Some("New Display Name"));
            }
            other => panic!("expected Instance::Rename, got {other:?}"),
        }

        let rename_empty = Cli::try_parse_from(["craft-port-cli", "instance", "rename"])
            .expect("rename without args should parse");
        match rename_empty.command {
            Some(Commands::Instance(InstanceArgs {
                command: InstanceCommand::Rename(args),
            })) => {
                assert!(args.instance.is_none());
                assert!(args.name.is_none());
            }
            other => panic!("expected Instance::Rename, got {other:?}"),
        }

        let rename_instance_only =
            Cli::try_parse_from(["craft-port-cli", "instance", "rename", "only-one"])
                .expect("rename with only instance should parse");
        match rename_instance_only.command {
            Some(Commands::Instance(InstanceArgs {
                command: InstanceCommand::Rename(args),
            })) => {
                assert_eq!(args.instance.as_deref(), Some("only-one"));
                assert!(args.name.is_none());
            }
            other => panic!("expected Instance::Rename, got {other:?}"),
        }

        let delete_default = Cli::try_parse_from(["craft-port-cli", "instance", "delete"])
            .expect("delete without args should parse");
        match delete_default.command {
            Some(Commands::Instance(InstanceArgs {
                command: InstanceCommand::Delete(args),
            })) => {
                assert!(args.instance.is_none());
                assert!(!args.yes);
            }
            other => panic!("expected Instance::Delete, got {other:?}"),
        }

        let delete_alias = Cli::try_parse_from(["craft-port-cli", "inst", "rm", "alpha", "-y"])
            .expect("rm -y should parse");
        match delete_alias.command {
            Some(Commands::Instance(InstanceArgs {
                command: InstanceCommand::Delete(args),
            })) => {
                assert_eq!(args.instance.as_deref(), Some("alpha"));
                assert!(args.yes);
            }
            other => panic!("expected Instance::Delete, got {other:?}"),
        }
    }
}
