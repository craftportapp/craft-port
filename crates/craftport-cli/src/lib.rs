// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

pub mod cli;
pub mod commands;
pub mod logging;
pub mod ui;

use std::{ffi::OsString, process::ExitCode};

use clap::{CommandFactory, FromArgMatches};

use craftport_core::{LauncherConfig, LauncherDirs};
use craftport_i18n::{apply_language, t};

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

    // Load i18n first so help text is localized
    let loaded = LauncherDirs::new().and_then(|dirs| {
        let cfg = LauncherConfig::load_or_recommended(&dirs.config_file())?;
        Ok((dirs, cfg))
    });

    if let Ok((_, cfg)) = &loaded {
        apply_language(cfg.language);
    }

    let after_help = match mode {
        EntryMode::StandaloneCli => t!(
            "cli-help-standalone",
            "Run without a subcommand to open interactive mode."
        ),
        EntryMode::IntegratedGui => t!(
            "cli-help-integrated",
            "Run without arguments to launch the graphical interface."
        ),
    };

    let cmd = cli::Cli::command()
        .name(mode.bin_name())
        .bin_name(mode.bin_name())
        .about(t!("cli-about", "Craft Port command-line interface"))
        .after_help(after_help);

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

    cli.color.apply();

    let (dirs, config) = match loaded {
        Ok(v) => v,
        Err(err) => {
            ui::print_err(&t!(
                "cli-error-init-config",
                "Failed to initialize launcher configuration: {err}",
                err = err
            ));
            return Some(ExitCode::FAILURE);
        }
    };

    let _log_guard = logging::init_logging(&dirs.logs_dir(), cli.verbose);
    let rt = match tokio::runtime::Runtime::new() {
        Ok(rt) => rt,
        Err(err) => {
            ui::print_err(&t!(
                "cli-error-init-runtime",
                "Failed to initialize Tokio runtime: {err}",
                err = err
            ));
            return Some(ExitCode::FAILURE);
        }
    };

    let ctx = CliContext::new(dirs, config, cli.non_interactive);

    let result = match cli.command {
        Some(cli::Commands::Launch(args)) => rt.block_on(commands::launch::run(&ctx, &args)),
        Some(cli::Commands::Interactive) | None => rt.block_on(commands::interactive::run(&ctx)),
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
                ui::print_err(&err.to_string());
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
