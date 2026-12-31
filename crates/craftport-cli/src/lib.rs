// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

pub mod cli;
pub mod commands;
pub mod logging;
pub mod theme;
pub mod ui;

#[cfg(test)]
pub(crate) mod test_util;

use std::{ffi::OsString, process::ExitCode};

use clap::{CommandFactory, FromArgMatches};

use craftport_core::{LauncherConfig, LauncherDirs};
use craftport_i18n::{apply_language, t};
use tracing::warn;

use crate::commands::CliContext;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryMode {
    /// Standalone `craft-port-cli` binary (no args -> interactive mode).
    StandaloneCli,
    /// Integrated in `craft-port` (no args -> fall through to GTK GUI).
    IntegratedGui,
}

impl EntryMode {
    pub const fn bin_name(self) -> &'static str {
        match self {
            Self::StandaloneCli => "craft-port-cli",
            Self::IntegratedGui => "craft-port",
        }
    }
}

pub fn try_run_from_env(mode: EntryMode) -> Option<ExitCode> {
    let raw_args: Vec<OsString> = std::env::args_os().collect();

    // Fall through to GTK GUI when invoked with no arguments.
    if mode == EntryMode::IntegratedGui && raw_args.len() <= 1 {
        return None;
    }

    let after_help = match mode {
        EntryMode::StandaloneCli => "Run without a subcommand to open interactive mode.",
        EntryMode::IntegratedGui => "Run without arguments to launch the graphical interface.",
    };

    let dirs_res = LauncherDirs::new();
    let theme_err = match &dirs_res {
        Ok(dirs) => match theme::Theme::load_or_default(&dirs.cli_theme_file()) {
            Ok(t) => {
                theme::init(t);
                None
            }
            Err(err) => Some(err),
        },
        Err(_) => None,
    };

    let cmd = cli::Cli::command()
        .name(mode.bin_name())
        .bin_name(mode.bin_name())
        .after_help(after_help)
        .styles(theme::current().clap_styles());

    let matches = match cmd.try_get_matches_from(raw_args) {
        Ok(m) => m,
        Err(err) => {
            let _ = err.print();
            let code = u8::try_from(err.exit_code()).unwrap_or(1);
            return Some(ExitCode::from(code));
        }
    };

    let cli = match cli::Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(err) => {
            let _ = err.print();
            let code = u8::try_from(err.exit_code()).unwrap_or(1);
            return Some(ExitCode::from(code));
        }
    };

    // Return early if a D-Bus activation flag is present
    if mode == EntryMode::IntegratedGui && cli.gapplication_service {
        return None;
    }

    let loaded = dirs_res.and_then(|dirs| {
        let cfg = LauncherConfig::load_or_recommended(&dirs.config_file())?;
        Ok((dirs, cfg))
    });

    if let Some(lang) = cli.lang {
        apply_language(lang.into());
    } else if let Ok((_, cfg)) = &loaded {
        apply_language(cfg.language);
    }

    cli.color.apply();

    let (dirs, config) = match loaded {
        Ok(v) => v,
        Err(err) => {
            ui::print_error(
                cli.json,
                &t!(
                    "cli-error-init-config",
                    "Failed to initialize launcher configuration: {err}",
                    err = err
                ),
            );
            return Some(ExitCode::FAILURE);
        }
    };

    let _log_guard = logging::init_logging(&dirs.logs_dir(), cli.color, cli.verbose);

    let rt = match tokio::runtime::Runtime::new() {
        Ok(rt) => rt,
        Err(err) => {
            ui::print_error(
                cli.json,
                &t!(
                    "cli-error-init-runtime",
                    "Failed to initialize Tokio runtime: {err}",
                    err = err
                ),
            );
            return Some(ExitCode::FAILURE);
        }
    };

    let ctx = CliContext::new(dirs, config, cli.non_interactive, cli.json);

    if let Some(err) = theme_err {
        warn!("Failed to load CLI theme, using default theme: {err}");
        ctx.print_warn(&t!(
            "cli-error-init-load-theme",
            "Failed to load CLI theme, using default theme: {err}",
            err = err
        ));
    }

    let result = match cli.command {
        Some(cli::Commands::Launch(args)) => rt.block_on(commands::launch::run(&ctx, &args)),
        Some(cli::Commands::Instance(args)) => rt.block_on(commands::instance::run(&ctx, &args)),
        Some(cli::Commands::Interactive) | None => rt.block_on(commands::interactive::run(&ctx)),
        Some(cli::Commands::Account(args)) => rt.block_on(commands::account::run(&ctx, &args)),
        Some(cli::Commands::BadApple(args)) => rt.block_on(commands::bad_apple::run(&ctx, &args)),
    };

    let code = match result {
        Ok(()) => {
            let _ = ctx.finish_outro(t!("cli-interactive-outro", "Exited"));
            ExitCode::SUCCESS
        }
        Err(err)
            if err
                .downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::Interrupted) =>
        {
            ExitCode::from(130)
        }
        Err(err) => {
            if ctx.has_intro() {
                let _ = ctx.cancel_outro(err.to_string());
            } else {
                // Only print command execution errors here
                // do not print errors during execution.
                ui::print_error(cli.json, &err.to_string());
            }
            ExitCode::FAILURE
        }
    };

    Some(code)
}

pub fn run_standalone() -> ExitCode {
    try_run_from_env(EntryMode::StandaloneCli).unwrap_or(ExitCode::FAILURE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_entry_mode_bin_name() {
        assert_eq!(EntryMode::StandaloneCli.bin_name(), "craft-port-cli");
        assert_eq!(EntryMode::IntegratedGui.bin_name(), "craft-port");
    }
}
