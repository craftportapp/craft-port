// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;

use anyhow::bail;
use clap::{Args, Subcommand, ValueEnum};

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum)]
pub enum Compression {
    #[default]
    Deflate = 0,
}

impl TryFrom<u8> for Compression {
    type Error = anyhow::Error;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::Deflate),
            other => bail!("Unsupported compression method: {other}"),
        }
    }
}

impl std::fmt::Display for Compression {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Deflate => f.write_str("deflate"),
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Default)]
pub enum PixelFormat {
    #[default]
    Gray1 = 0,
    Gray4 = 1,
    Gray8 = 2,
}

impl PixelFormat {
    pub const fn width_alignment(self) -> u16 {
        match self {
            Self::Gray1 => 8,
            Self::Gray4 => 2,
            Self::Gray8 => 1,
        }
    }

    pub const fn row_bytes(self, width: u16) -> usize {
        let w = width as usize;
        match self {
            Self::Gray1 => w / 8,
            Self::Gray4 => w / 2,
            Self::Gray8 => w,
        }
    }
}

impl TryFrom<u8> for PixelFormat {
    type Error = anyhow::Error;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::Gray1),
            1 => Ok(Self::Gray4),
            2 => Ok(Self::Gray8),
            other => bail!("Unsupported pixel format: {other}"),
        }
    }
}

impl std::fmt::Display for PixelFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Gray1 => f.write_str("gray1"),
            Self::Gray4 => f.write_str("gray4"),
            Self::Gray8 => f.write_str("gray8"),
        }
    }
}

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

    /// Output width in pixels (1..1024; multiple of 8 for gray1, even for gray4)
    #[arg(long, default_value_t = 64)]
    pub width: u16,

    /// Output height in pixels (must be even, < 1024)
    #[arg(long, default_value_t = 48)]
    pub height: u16,

    /// Output frame rate
    #[arg(long, default_value_t = 30)]
    pub fps: u8,

    /// Grayscale binarization threshold (0..=255, gray1 only)
    #[arg(long, default_value_t = 128)]
    pub threshold: u8,

    /// Pixel format
    #[arg(long, value_enum, default_value_t)]
    pub format: PixelFormat,

    /// Compression algorithm
    #[arg(long, value_enum, default_value_t)]
    pub compression: Compression,
}
