// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;

use clap::{Args, Subcommand};

#[derive(Debug, Args)]
pub struct BadAppleArgs {
    #[command(subcommand)]
    pub command: BadAppleCommand,
}

#[derive(Debug, Subcommand)]
pub enum BadAppleCommand {
    Play(PlayArgs),
    Encode(EncodeArgs),
}

#[derive(Debug, Args)]
pub struct PlayArgs {
    /// Path to a .ba1b animation file
    pub path: PathBuf,
}

#[derive(Debug, Args)]
pub struct EncodeArgs {
    /// Path to the input video file
    pub input: PathBuf,

    /// Path to the output .ba1b file
    #[arg(short, long)]
    pub output: PathBuf,

    /// Output width in pixels (must be a multiple of 8, < 1024)
    #[arg(long, default_value_t = 64)]
    pub width: u16,

    /// Output height in pixels (must be even, < 1024)
    #[arg(long, default_value_t = 48)]
    pub height: u16,

    /// Output frame rate
    #[arg(long, default_value_t = 30)]
    pub fps: u8,

    /// Grayscale binarization threshold (0..=255)
    #[arg(long, default_value_t = 128)]
    pub threshold: u8,
}
