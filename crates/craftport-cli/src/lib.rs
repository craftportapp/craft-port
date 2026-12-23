// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

pub mod cli;
use std::{ffi::OsString, process::ExitCode};

use clap::{CommandFactory, FromArgMatches};
use craftport_core::{LauncherConfig, LauncherDirs};
use craftport_i18n::{LocalizeError, apply_language, t};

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
    if mode == EntryMode::IntegratedGui && (cli.gapplication_service || cli.command.is_none()) {
        return None;
    }

    cli.color.apply();

    let (dirs, config) = match loaded {
        Ok(v) => v,
        Err(err) => {
            eprintln!(
                "Failed to initialize launcher configuration: {}",
                err.to_i18n()
            );
            return Some(ExitCode::FAILURE);
        }
    };

    let code = match cli.command {
        Some(cli::Commands::Launch(args)) => {
            eprintln!(
                "TODO: launch {args:?} (config dir: {})",
                dirs.config_dir().display()
            );
            let _ = config;
            ExitCode::SUCCESS
        }
        Some(cli::Commands::Interactive) | None => {
            eprintln!("TODO: interactive mode");
            ExitCode::SUCCESS
        }
    };

    Some(code)
}

pub fn run_standalone() -> ExitCode {
    try_run_from_env(EntryMode::StandaloneCli).unwrap_or(ExitCode::FAILURE)
}
