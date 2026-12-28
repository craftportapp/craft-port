// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use clap::{Args, Parser, Subcommand, ValueEnum};
use craftport_common::Language;
use craftport_core::{InstancesSortBy, SortOrder};
use serde::Serialize;

use crate::theme;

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
                console::set_colors_enabled(true);
                console::set_colors_enabled_stderr(true);
            }
            Self::Never => {
                owo_colors::set_override(false);
                console::set_colors_enabled(false);
                console::set_colors_enabled_stderr(false);
            }
            Self::Auto => {
                // `console` has no unset API and relies on single-invocation startup.
                owo_colors::unset_override();
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum LangChoice {
    System,
    #[value(name = "en-US", alias = "en")]
    English,
    #[value(name = "zh-CN", alias = "zh")]
    SimplifiedChinese,
    #[value(name = "en-Qabs", alias = "upside-down")]
    UpsideDownEnglish,
    #[value(name = "zh-Qabm", alias = "martian")]
    MartianChinese,
}

impl From<LangChoice> for Language {
    fn from(lang: LangChoice) -> Self {
        match lang {
            LangChoice::System => Language::System,
            LangChoice::English => Language::English,
            LangChoice::SimplifiedChinese => Language::SimplifiedChinese,
            LangChoice::UpsideDownEnglish => Language::UpsideDownEnglish,
            LangChoice::MartianChinese => Language::MartianChinese,
        }
    }
}

/// Craft Port — Minecraft launcher
#[derive(Parser)]
#[command(version, styles = theme::DEFAULT.clap_styles())]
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

    /// Override the display language for this invocation
    #[arg(long, value_enum, ignore_case = true, global = true)]
    pub lang: Option<LangChoice>,

    /// Output machine-readable JSON on stdout (implies --non-interactive)
    #[arg(long, global = true)]
    pub json: bool,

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
    /// Manage Minecraft instances
    #[command(visible_alias = "inst")]
    Instance(InstanceArgs),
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
    use super::*;
    use clap::CommandFactory;
    use owo_colors::{OwoColorize, Stream};

    #[test]
    fn test_cli_defaults_without_subcommand() {
        let cli = Cli::try_parse_from(["craft-port-cli"]).expect("empty args should parse");
        assert!(!cli.verbose);
        assert!(!cli.non_interactive);
        assert_eq!(cli.color, ColorChoice::Auto);
        assert!(cli.lang.is_none());
        assert!(!cli.json);
        assert!(!cli.gapplication_service);
        assert!(cli.command.is_none());
    }

    #[test]
    fn test_cli_command_debug_assert() {
        Cli::command().debug_assert();
    }

    #[test]
    fn test_cli_launch_args_and_global_flags() {
        let cli = Cli::try_parse_from([
            "craft-port-cli",
            "--verbose",
            "launch",
            "my-instance",
            "--account",
            "Steve",
            "--allow-java-fallback",
            "--detach",
            "--bypass-manual",
            "--non-interactive",
            "--color",
            "never",
        ])
        .expect("launch args should parse");

        assert!(cli.verbose);
        assert!(cli.non_interactive);
        assert_eq!(cli.color, ColorChoice::Never);
        match cli.command {
            Some(Commands::Launch(args)) => {
                assert_eq!(args.instance.as_deref(), Some("my-instance"));
                assert_eq!(args.account.as_deref(), Some("Steve"));
                assert!(args.allow_java_fallback);
                assert!(args.detach);
                assert!(args.bypass_manual);
            }
            other => panic!("expected Launch command, got {other:?}"),
        }

        // Short flags should also parse identically.
        let short = Cli::try_parse_from([
            "craft-port-cli",
            "-v",
            "launch",
            "inst-1",
            "-a",
            "Alex",
            "-d",
        ])
        .expect("short launch args should parse");
        assert!(short.verbose);
        match short.command {
            Some(Commands::Launch(args)) => {
                assert_eq!(args.instance.as_deref(), Some("inst-1"));
                assert_eq!(args.account.as_deref(), Some("Alex"));
                assert!(args.detach);
                assert!(!args.allow_java_fallback);
                assert!(!args.bypass_manual);
            }
            other => panic!("expected Launch command, got {other:?}"),
        }
    }

    #[test]
    fn test_cli_interactive_subcommand_and_alias() {
        let full = Cli::try_parse_from(["craft-port-cli", "interactive"])
            .expect("interactive subcommand should parse");
        assert!(matches!(full.command, Some(Commands::Interactive)));

        let alias =
            Cli::try_parse_from(["craft-port-cli", "i"]).expect("interactive alias should parse");
        assert!(matches!(alias.command, Some(Commands::Interactive)));
    }

    #[test]
    fn test_cli_hidden_gapplication_service_flag() {
        let cli = Cli::try_parse_from(["craft-port", "--gapplication-service"])
            .expect("hidden D-Bus activation flag should parse");
        assert!(cli.gapplication_service);
        assert!(cli.command.is_none());
    }

    #[test]
    fn test_cli_invalid_color_choice_fails() {
        let err = Cli::try_parse_from(["craft-port-cli", "--color", "invalid"]);
        assert!(err.is_err(), "unknown color choice should fail parsing");
    }

    #[test]
    fn test_cli_lang_values_aliases_case_insensitivity_and_global_position() {
        let cases = [
            ("system", LangChoice::System),
            ("SYSTEM", LangChoice::System),
            ("en-US", LangChoice::English),
            ("en-us", LangChoice::English),
            ("en", LangChoice::English),
            ("EN", LangChoice::English),
            ("zh-CN", LangChoice::SimplifiedChinese),
            ("zh-cn", LangChoice::SimplifiedChinese),
            ("zh", LangChoice::SimplifiedChinese),
            ("ZH", LangChoice::SimplifiedChinese),
            ("en-Qabs", LangChoice::UpsideDownEnglish),
            ("en-qabs", LangChoice::UpsideDownEnglish),
            ("upside-down", LangChoice::UpsideDownEnglish),
            ("Upside-Down", LangChoice::UpsideDownEnglish),
            ("zh-Qabm", LangChoice::MartianChinese),
            ("zh-qabm", LangChoice::MartianChinese),
            ("martian", LangChoice::MartianChinese),
            ("MARTIAN", LangChoice::MartianChinese),
        ];

        for (raw, expected) in cases {
            let cli = Cli::try_parse_from(["craft-port-cli", "--lang", raw])
                .unwrap_or_else(|err| panic!("--lang {raw} should parse: {err}"));
            assert_eq!(cli.lang, Some(expected), "failed for input '{raw}'");
        }

        // Global --lang should work both before and after a subcommand.
        let before = Cli::try_parse_from(["craft-port-cli", "--lang", "zh", "launch", "my-inst"])
            .expect("--lang before subcommand should parse");
        assert_eq!(before.lang, Some(LangChoice::SimplifiedChinese));
        assert!(matches!(before.command, Some(Commands::Launch(_))));

        let after = Cli::try_parse_from(["craft-port-cli", "launch", "my-inst", "--lang", "en-US"])
            .expect("--lang after subcommand should parse");
        assert_eq!(after.lang, Some(LangChoice::English));
        assert!(matches!(after.command, Some(Commands::Launch(_))));
    }

    #[test]
    fn test_cli_invalid_lang_fails() {
        for invalid in ["fr-FR", "en_US", ""] {
            let err = Cli::try_parse_from(["craft-port-cli", "--lang", invalid]);
            assert!(
                err.is_err(),
                "unsupported lang '{invalid}' should fail parsing"
            );
        }
    }

    #[test]
    fn test_cli_json_global_flag_and_no_short_alias() {
        let before = Cli::try_parse_from(["craft-port-cli", "--json", "launch", "my-inst"])
            .expect("--json before subcommand should parse");
        assert!(before.json);
        assert!(matches!(before.command, Some(Commands::Launch(_))));

        let after = Cli::try_parse_from(["craft-port-cli", "launch", "my-inst", "--json"])
            .expect("--json after subcommand should parse");
        assert!(after.json);
        assert!(matches!(after.command, Some(Commands::Launch(_))));

        let short_err = Cli::try_parse_from(["craft-port-cli", "-j"]);
        assert!(
            short_err.is_err(),
            "-j should not be accepted as a short alias for --json"
        );
    }

    #[test]
    fn test_lang_choice_into_language() {
        assert_eq!(Language::from(LangChoice::System), Language::System);
        assert_eq!(Language::from(LangChoice::English), Language::English);
        assert_eq!(
            Language::from(LangChoice::SimplifiedChinese),
            Language::SimplifiedChinese
        );
        assert_eq!(
            Language::from(LangChoice::UpsideDownEnglish),
            Language::UpsideDownEnglish
        );
        assert_eq!(
            Language::from(LangChoice::MartianChinese),
            Language::MartianChinese
        );
    }

    #[test]
    fn test_color_choice_apply_always_and_never() {
        const ENV_VAR: &str = "CRAFTPORT_CLI_COLOR_APPLY_TEST_MODE";
        match std::env::var(ENV_VAR).ok().as_deref() {
            Some("always") => {
                ColorChoice::Always.apply();
                assert!(console::colors_enabled());
                assert!(console::colors_enabled_stderr());
                let styled = "ok"
                    .if_supports_color(Stream::Stderr, |t| t.green())
                    .to_string();
                assert!(
                    styled.contains("\x1b["),
                    "expected ANSI escape sequence with ColorChoice::Always, got: {styled:?}"
                );
                return;
            }
            Some("never") => {
                ColorChoice::Never.apply();
                assert!(!console::colors_enabled());
                assert!(!console::colors_enabled_stderr());
                let styled = "ok"
                    .if_supports_color(Stream::Stderr, |t| t.green())
                    .to_string();
                assert!(
                    !styled.contains('\x1b'),
                    "expected plain output with ColorChoice::Never, got: {styled:?}"
                );
                return;
            }
            Some(other) => panic!("unexpected {ENV_VAR} value: {other}"),
            None => {}
        }

        for (mode, extra_env) in [
            ("always", ("NO_COLOR", "1")),
            ("never", ("CLICOLOR_FORCE", "1")),
        ] {
            craftport_common::test_util::run_in_isolated_subprocess_with_env(
                "cli::tests::test_color_choice_apply_always_and_never",
                ENV_VAR,
                &[(ENV_VAR, mode), extra_env],
                &["NO_COLOR", "CLICOLOR", "CLICOLOR_FORCE", "FORCE_COLOR"],
            );
        }
    }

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
