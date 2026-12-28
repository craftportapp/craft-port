// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Independent theme system
//! Gotta have hardcore support for ricing!

use std::{fmt, path::Path, str::FromStr, sync::OnceLock};

use craftport_core::ModLoader;
use serde::{Deserialize, Serialize};
use tracing::info;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    // Standard ANSI colors (30–37)
    Black,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    White,
    // Bright ANSI colors (90–97)
    BrightBlack,
    BrightRed,
    BrightGreen,
    BrightYellow,
    BrightBlue,
    BrightMagenta,
    BrightCyan,
    BrightWhite,
    // 24-bit TrueColor
    Rgb(u8, u8, u8),
}

impl Color {
    pub const fn to_owo(self) -> owo_colors::DynColors {
        use owo_colors::{AnsiColors, DynColors};
        match self {
            Self::Black => DynColors::Ansi(AnsiColors::Black),
            Self::Blue => DynColors::Ansi(AnsiColors::Blue),
            Self::Cyan => DynColors::Ansi(AnsiColors::Cyan),
            Self::Green => DynColors::Ansi(AnsiColors::Green),
            Self::Magenta => DynColors::Ansi(AnsiColors::Magenta),
            Self::Red => DynColors::Ansi(AnsiColors::Red),
            Self::White => DynColors::Ansi(AnsiColors::White),
            Self::Yellow => DynColors::Ansi(AnsiColors::Yellow),
            Self::BrightBlack => DynColors::Ansi(AnsiColors::BrightBlack),
            Self::BrightBlue => DynColors::Ansi(AnsiColors::BrightBlue),
            Self::BrightCyan => DynColors::Ansi(AnsiColors::BrightCyan),
            Self::BrightGreen => DynColors::Ansi(AnsiColors::BrightGreen),
            Self::BrightMagenta => DynColors::Ansi(AnsiColors::BrightMagenta),
            Self::BrightRed => DynColors::Ansi(AnsiColors::BrightRed),
            Self::BrightWhite => DynColors::Ansi(AnsiColors::BrightWhite),
            Self::BrightYellow => DynColors::Ansi(AnsiColors::BrightYellow),
            Self::Rgb(r, g, b) => DynColors::Rgb(r, g, b),
        }
    }

    pub const fn to_comfy(self) -> comfy_table::Color {
        match self {
            Self::Black => comfy_table::Color::Black,
            Self::Red => comfy_table::Color::DarkRed,
            Self::Green => comfy_table::Color::DarkGreen,
            Self::Yellow => comfy_table::Color::DarkYellow,
            Self::Blue => comfy_table::Color::DarkBlue,
            Self::Magenta => comfy_table::Color::DarkMagenta,
            Self::Cyan => comfy_table::Color::DarkCyan,
            Self::White => comfy_table::Color::Grey,
            Self::BrightBlack => comfy_table::Color::DarkGrey,
            Self::BrightRed => comfy_table::Color::Red,
            Self::BrightGreen => comfy_table::Color::Green,
            Self::BrightYellow => comfy_table::Color::Yellow,
            Self::BrightBlue => comfy_table::Color::Blue,
            Self::BrightMagenta => comfy_table::Color::Magenta,
            Self::BrightCyan => comfy_table::Color::Cyan,
            Self::BrightWhite => comfy_table::Color::White,
            Self::Rgb(r, g, b) => comfy_table::Color::Rgb { r, g, b },
        }
    }

    pub const fn to_clap(self) -> clap::builder::styling::Color {
        use clap::builder::styling::{AnsiColor, Color as ClapColor, RgbColor};
        match self {
            Self::Black => ClapColor::Ansi(AnsiColor::Black),
            Self::Red => ClapColor::Ansi(AnsiColor::Red),
            Self::Green => ClapColor::Ansi(AnsiColor::Green),
            Self::Yellow => ClapColor::Ansi(AnsiColor::Yellow),
            Self::Blue => ClapColor::Ansi(AnsiColor::Blue),
            Self::Magenta => ClapColor::Ansi(AnsiColor::Magenta),
            Self::Cyan => ClapColor::Ansi(AnsiColor::Cyan),
            Self::White => ClapColor::Ansi(AnsiColor::White),
            Self::BrightBlack => ClapColor::Ansi(AnsiColor::BrightBlack),
            Self::BrightRed => ClapColor::Ansi(AnsiColor::BrightRed),
            Self::BrightGreen => ClapColor::Ansi(AnsiColor::BrightGreen),
            Self::BrightYellow => ClapColor::Ansi(AnsiColor::BrightYellow),
            Self::BrightBlue => ClapColor::Ansi(AnsiColor::BrightBlue),
            Self::BrightMagenta => ClapColor::Ansi(AnsiColor::BrightMagenta),
            Self::BrightCyan => ClapColor::Ansi(AnsiColor::BrightCyan),
            Self::BrightWhite => ClapColor::Ansi(AnsiColor::BrightWhite),
            Self::Rgb(r, g, b) => ClapColor::Rgb(RgbColor(r, g, b)),
        }
    }

    pub fn to_indicatif(self) -> std::borrow::Cow<'static, str> {
        use std::borrow::Cow;
        match self {
            Self::Black => Cow::Borrowed("black"),
            Self::Red => Cow::Borrowed("red"),
            Self::Green => Cow::Borrowed("green"),
            Self::Yellow => Cow::Borrowed("yellow"),
            Self::Blue => Cow::Borrowed("blue"),
            Self::Magenta => Cow::Borrowed("magenta"),
            Self::Cyan => Cow::Borrowed("cyan"),
            Self::White => Cow::Borrowed("white"),
            Self::BrightBlack => Cow::Borrowed("black.bright"),
            Self::BrightRed => Cow::Borrowed("red.bright"),
            Self::BrightGreen => Cow::Borrowed("green.bright"),
            Self::BrightYellow => Cow::Borrowed("yellow.bright"),
            Self::BrightBlue => Cow::Borrowed("blue.bright"),
            Self::BrightMagenta => Cow::Borrowed("magenta.bright"),
            Self::BrightCyan => Cow::Borrowed("cyan.bright"),
            Self::BrightWhite => Cow::Borrowed("white.bright"),
            Self::Rgb(r, g, b) => {
                let r6 = (u16::from(r) * 5 + 127) / 255;
                let g6 = (u16::from(g) * 5 + 127) / 255;
                let b6 = (u16::from(b) * 5 + 127) / 255;
                Cow::Owned((16 + 36 * r6 + 6 * g6 + b6).to_string())
            }
        }
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            Self::Black => f.write_str("black"),
            Self::Red => f.write_str("red"),
            Self::Green => f.write_str("green"),
            Self::Yellow => f.write_str("yellow"),
            Self::Blue => f.write_str("blue"),
            Self::Magenta => f.write_str("magenta"),
            Self::Cyan => f.write_str("cyan"),
            Self::White => f.write_str("white"),
            Self::BrightBlack => f.write_str("bright-black"),
            Self::BrightRed => f.write_str("bright-red"),
            Self::BrightGreen => f.write_str("bright-green"),
            Self::BrightYellow => f.write_str("bright-yellow"),
            Self::BrightBlue => f.write_str("bright-blue"),
            Self::BrightMagenta => f.write_str("bright-magenta"),
            Self::BrightCyan => f.write_str("bright-cyan"),
            Self::BrightWhite => f.write_str("bright-white"),
            Self::Rgb(r, g, b) => write!(f, "#{r:02x}{g:02x}{b:02x}"),
        }
    }
}

impl FromStr for Color {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let trimmed = s.trim();
        if let Some(hex) = trimmed.strip_prefix('#') {
            if hex.len() != 6 || !hex.is_ascii() {
                return Err(format!("invalid hex color '{trimmed}', expected '#rrggbb'"));
            }
            let r = u8::from_str_radix(&hex[0..2], 16)
                .map_err(|_| format!("invalid hex color '{trimmed}'"))?;
            let g = u8::from_str_radix(&hex[2..4], 16)
                .map_err(|_| format!("invalid hex color '{trimmed}'"))?;
            let b = u8::from_str_radix(&hex[4..6], 16)
                .map_err(|_| format!("invalid hex color '{trimmed}'"))?;
            return Ok(Self::Rgb(r, g, b));
        }

        match trimmed.to_ascii_lowercase().replace('_', "-").as_str() {
            "black" => Ok(Self::Black),
            "red" => Ok(Self::Red),
            "green" => Ok(Self::Green),
            "yellow" => Ok(Self::Yellow),
            "blue" => Ok(Self::Blue),
            "magenta" => Ok(Self::Magenta),
            "cyan" => Ok(Self::Cyan),
            "white" => Ok(Self::White),
            "bright-black" => Ok(Self::BrightBlack),
            "bright-red" => Ok(Self::BrightRed),
            "bright-green" => Ok(Self::BrightGreen),
            "bright-yellow" => Ok(Self::BrightYellow),
            "bright-blue" => Ok(Self::BrightBlue),
            "bright-magenta" => Ok(Self::BrightMagenta),
            "bright-cyan" => Ok(Self::BrightCyan),
            "bright-white" => Ok(Self::BrightWhite),
            _ => Err(format!("unknown color '{trimmed}'")),
        }
    }
}

impl Serialize for Color {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.collect_str(self)
    }
}

impl<'de> serde::Deserialize<'de> for Color {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fg: Option<Color>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dim: bool,
}

impl Style {
    pub const fn new() -> Self {
        Self {
            fg: None,
            bold: false,
            dim: false,
        }
    }

    pub const fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    pub const fn fg(mut self, color: Color) -> Self {
        self.fg = Some(color);
        self
    }

    pub const fn dim(mut self) -> Self {
        self.dim = true;
        self
    }

    pub fn to_owo(self) -> owo_colors::Style {
        let mut style = owo_colors::Style::new();
        if let Some(color) = self.fg {
            style = style.color(color.to_owo());
        }

        if self.bold {
            style = style.bold();
        }
        if self.dim {
            style = style.dimmed();
        }
        style
    }

    pub fn apply_to_cell(self, cell: comfy_table::Cell) -> comfy_table::Cell {
        let mut cell = cell;
        if let Some(color) = self.fg {
            cell = cell.fg(color.to_comfy());
        }

        if self.bold {
            cell = cell.add_attribute(comfy_table::Attribute::Bold);
        }
        if self.dim {
            cell = cell.add_attribute(comfy_table::Attribute::Dim);
        }

        cell
    }

    pub const fn to_clap(self) -> clap::builder::styling::Style {
        let mut style = clap::builder::styling::Style::new();
        if let Some(color) = self.fg {
            style = style.fg_color(Some(color.to_clap()));
        }

        if self.bold {
            style = style.bold();
        }
        if self.dim {
            style = style.dimmed();
        }

        style
    }

    pub fn to_indicatif(self) -> String {
        let mut parts = Vec::with_capacity(3);
        if let Some(color) = self.fg {
            parts.push(color.to_indicatif());
        }
        if self.bold {
            parts.push(std::borrow::Cow::Borrowed("bold"));
        }
        if self.dim {
            parts.push(std::borrow::Cow::Borrowed("dim"));
        }
        parts.join(".")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProgressTheme {
    pub spinner: Style,
    pub bar_filled: Style,
    pub bar_remaining: Style,
}

impl Default for ProgressTheme {
    fn default() -> Self {
        DEFAULT.progress
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LoaderTheme {
    pub vanilla: Style,
    pub fabric: Style,
    pub forge: Style,
    pub neoforge: Style,
    pub quilt: Style,
}

impl Default for LoaderTheme {
    fn default() -> Self {
        DEFAULT.loader
    }
}

impl LoaderTheme {
    pub const fn get(&self, loader: ModLoader) -> Style {
        match loader {
            ModLoader::Vanilla => self.vanilla,
            ModLoader::Fabric => self.fabric,
            ModLoader::Forge => self.forge,
            ModLoader::NeoForge => self.neoforge,
            ModLoader::Quilt => self.quilt,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HelpTheme {
    pub header: Style,
    pub usage: Style,
    pub literal: Style,
    pub placeholder: Style,
    pub valid: Style,
    pub invalid: Style,
    pub error: Style,
}

impl Default for HelpTheme {
    fn default() -> Self {
        DEFAULT.help
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    // General style
    pub title: Style,
    pub section: Style,
    pub muted: Style,
    pub emphasis: Style,
    pub ok: Style,
    pub warn: Style,
    pub error: Style,
    pub active: Style,
    pub tag: Style,
    pub table_header: Style,

    // Special subgroup
    pub progress: ProgressTheme,
    pub loader: LoaderTheme,
    pub help: HelpTheme,
}

pub const DEFAULT: Theme = Theme {
    title: Style::new().fg(Color::Cyan).bold(),
    section: Style::new().fg(Color::Green).bold(),
    muted: Style::new().dim(),
    emphasis: Style::new().bold(),
    ok: Style::new().fg(Color::Green).bold(),
    warn: Style::new().fg(Color::Yellow).bold(),
    error: Style::new().fg(Color::Red).bold(),
    active: Style::new().fg(Color::Green).bold(),
    tag: Style::new().fg(Color::Magenta),
    table_header: Style::new().fg(Color::BrightCyan).bold(),

    progress: ProgressTheme {
        spinner: Style::new().fg(Color::Cyan),
        bar_filled: Style::new().fg(Color::Cyan),
        bar_remaining: Style::new().dim(),
    },
    loader: LoaderTheme {
        vanilla: Style::new().fg(Color::BrightBlack),
        fabric: Style::new().fg(Color::Green),
        forge: Style::new().fg(Color::Yellow),
        neoforge: Style::new().fg(Color::Red),
        quilt: Style::new().fg(Color::Magenta),
    },
    // Straight up copied from cargo's help colors.
    help: HelpTheme {
        header: Style::new().fg(Color::BrightGreen).bold(),
        usage: Style::new().fg(Color::BrightGreen).bold(),
        literal: Style::new().fg(Color::BrightCyan).bold(),
        placeholder: Style::new().fg(Color::Cyan),
        valid: Style::new().fg(Color::BrightCyan).bold(),
        invalid: Style::new().fg(Color::Yellow).bold(),
        error: Style::new().fg(Color::BrightRed).bold(),
    },
};

impl Default for Theme {
    fn default() -> Self {
        DEFAULT
    }
}

impl Theme {
    pub const fn clap_styles(&self) -> clap::builder::Styles {
        clap::builder::Styles::styled()
            .header(self.help.header.to_clap())
            .usage(self.help.usage.to_clap())
            .literal(self.help.literal.to_clap())
            .placeholder(self.help.placeholder.to_clap())
            .valid(self.help.valid.to_clap())
            .invalid(self.help.invalid.to_clap())
            .error(self.help.error.to_clap())
    }

    pub fn to_toml(&self) -> anyhow::Result<String> {
        Ok(toml::to_string_pretty(self)?)
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        let content = self.to_toml()?;

        craftport_common::fs::write_atomic(path, content.as_bytes())?;

        info!("CLI theme configuration saved to {}", path.display());
        Ok(())
    }

    pub fn load_or_default(path: &Path) -> anyhow::Result<Self> {
        if !path.exists() {
            info!("CLI theme configuration file not found, using default theme");

            DEFAULT.save(path)?;
            return Ok(DEFAULT);
        }

        info!("Loading configuration from {}", path.display());

        let content = std::fs::read_to_string(path)?;

        let theme = toml::from_str(&content)?;

        Ok(theme)
    }
}

static CURRENT: OnceLock<Theme> = OnceLock::new();

pub fn current() -> &'static Theme {
    CURRENT.get().unwrap_or(&DEFAULT)
}

pub fn init(theme: Theme) {
    let _ = CURRENT.set(theme);
}
