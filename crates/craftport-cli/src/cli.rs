// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

pub mod account;
pub mod bad_apple;
pub mod instance;
pub mod launch;

use clap::{Parser, Subcommand, ValueEnum};
use craftport_common::Language;

use crate::{
    cli::{
        account::AccountArgs, bad_apple::BadAppleArgs, instance::InstanceArgs, launch::LaunchArgs,
    },
    theme,
};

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
    /// Manage Minecraft accounts
    #[command(visible_alias = "acc")]
    Account(AccountArgs),
    #[command(name = "bad-apple", hide = true)]
    BadApple(BadAppleArgs),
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
    fn test_cli_bad_apple_hidden_subcommand() {
        use crate::cli::bad_apple::{BadAppleCommand, Compression, PixelFormat};

        let play = Cli::try_parse_from(["craft-port-cli", "bad-apple", "play", "/tmp/demo.ba1b"])
            .expect("hidden bad-apple play subcommand should parse");
        match play.command {
            Some(Commands::BadApple(args)) => match args.command {
                BadAppleCommand::Play(play_args) => {
                    assert_eq!(play_args.path, std::path::PathBuf::from("/tmp/demo.ba1b"));
                }
                other => panic!("expected Play subcommand, got {other:?}"),
            },
            other => panic!("expected BadApple command, got {other:?}"),
        }

        let encode_default = Cli::try_parse_from([
            "craft-port-cli",
            "bad-apple",
            "encode",
            "in.mp4",
            "-o",
            "out.ba1b",
        ])
        .expect("bad-apple encode with defaults should parse");
        match encode_default.command {
            Some(Commands::BadApple(args)) => match args.command {
                BadAppleCommand::Encode(enc) => {
                    assert_eq!(enc.input, std::path::PathBuf::from("in.mp4"));
                    assert_eq!(enc.output, std::path::PathBuf::from("out.ba1b"));
                    assert_eq!(enc.width, 64);
                    assert_eq!(enc.height, 48);
                    assert_eq!(enc.fps, 30);
                    assert_eq!(enc.threshold, 128);
                    assert_eq!(enc.format, PixelFormat::Gray1);
                    assert_eq!(enc.compression, Compression::Deflate);
                }
                other => panic!("expected Encode subcommand, got {other:?}"),
            },
            other => panic!("expected BadApple command, got {other:?}"),
        }

        let encode_custom = Cli::try_parse_from([
            "craft-port-cli",
            "bad-apple",
            "encode",
            "in.mp4",
            "--output",
            "out.ba1b",
            "--width",
            "80",
            "--height",
            "60",
            "--fps",
            "15",
            "--threshold",
            "96",
            "--format",
            "gray4",
            "--compression",
            "deflate",
        ])
        .expect("bad-apple encode with custom options should parse");
        match encode_custom.command {
            Some(Commands::BadApple(args)) => match args.command {
                BadAppleCommand::Encode(enc) => {
                    assert_eq!(enc.width, 80);
                    assert_eq!(enc.height, 60);
                    assert_eq!(enc.fps, 15);
                    assert_eq!(enc.threshold, 96);
                    assert_eq!(enc.format, PixelFormat::Gray4);
                    assert_eq!(enc.compression, Compression::Deflate);
                }
                other => panic!("expected Encode subcommand, got {other:?}"),
            },
            other => panic!("expected BadApple command, got {other:?}"),
        }

        let encode_gray8 = Cli::try_parse_from([
            "craft-port-cli",
            "bad-apple",
            "encode",
            "in.mp4",
            "-o",
            "out.ba1b",
            "--format",
            "gray8",
        ])
        .expect("bad-apple encode with gray8 format should parse");
        assert!(matches!(
            encode_gray8.command,
            Some(Commands::BadApple(args))
                if matches!(
                    args.command,
                    BadAppleCommand::Encode(ref enc) if enc.format == PixelFormat::Gray8
                )
        ));

        assert!(
            Cli::try_parse_from(["craft-port-cli", "bad-apple"]).is_err(),
            "bad-apple without subcommand should fail parsing"
        );
        assert!(
            Cli::try_parse_from(["craft-port-cli", "bad-apple", "play"]).is_err(),
            "bad-apple play without path should fail parsing"
        );
        assert!(
            Cli::try_parse_from(["craft-port-cli", "bad-apple", "encode", "in.mp4"]).is_err(),
            "bad-apple encode without --output should fail parsing"
        );
        assert!(
            Cli::try_parse_from([
                "craft-port-cli",
                "bad-apple",
                "encode",
                "in.mp4",
                "-o",
                "out.ba1b",
                "--format",
                "rgb24",
            ])
            .is_err(),
            "bad-apple encode with invalid format should fail parsing"
        );

        let help = Cli::command().render_help().to_string();
        assert!(
            !help.contains("bad-apple"),
            "hidden bad-apple subcommand should not appear in --help output"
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
}
