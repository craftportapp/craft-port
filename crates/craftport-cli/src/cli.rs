// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use clap::{
    Args, Parser, Subcommand, ValueEnum,
    builder::{
        Styles,
        styling::{AnsiColor, Effects},
    },
};
use craftport_common::Language;

/// Straight up copied from cargo's help colors.
const HELP_STYLES: Styles = Styles::styled()
    .header(AnsiColor::BrightGreen.on_default().effects(Effects::BOLD))
    .usage(AnsiColor::BrightGreen.on_default().effects(Effects::BOLD))
    .literal(AnsiColor::BrightCyan.on_default().effects(Effects::BOLD))
    .placeholder(AnsiColor::Cyan.on_default())
    .valid(AnsiColor::BrightCyan.on_default().effects(Effects::BOLD))
    .invalid(AnsiColor::Yellow.on_default().effects(Effects::BOLD))
    .error(AnsiColor::BrightRed.on_default().effects(Effects::BOLD));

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
#[command(version, styles = HELP_STYLES)]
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

        let exe = std::env::current_exe().expect("failed to resolve current test executable");
        for (mode, extra_env) in [
            ("always", ("NO_COLOR", "1")),
            ("never", ("CLICOLOR_FORCE", "1")),
        ] {
            let output = std::process::Command::new(&exe)
                .env(ENV_VAR, mode)
                .env_remove("NO_COLOR")
                .env_remove("CLICOLOR")
                .env_remove("CLICOLOR_FORCE")
                .env_remove("FORCE_COLOR")
                .env(extra_env.0, extra_env.1)
                .args([
                    "--exact",
                    "cli::tests::test_color_choice_apply_always_and_never",
                    "--test-threads=1",
                    "--nocapture",
                ])
                .output()
                .expect("failed to spawn isolated color test subprocess");

            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                output.status.success(),
                "isolated color test subprocess ({mode}) failed (status: {:?}):\nstdout:\n{stdout}\nstderr:\n{stderr}",
                output.status,
            );
            assert!(
                stdout.contains("1 passed;"),
                "expected isolated subprocess ({mode}) to execute test, got stdout:\n{stdout}"
            );
        }
    }
}
