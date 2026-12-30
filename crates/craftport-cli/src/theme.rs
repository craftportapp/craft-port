// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Independent theme system
//! Gotta have hardcore support for ricing!

use std::{fmt, path::Path, str::FromStr, sync::OnceLock};

use craftport_auth::AccountType;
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
pub struct AccountTypeTheme {
    pub microsoft: Style,
    pub offline: Style,
}

impl AccountTypeTheme {
    pub const fn get(&self, account_type: AccountType) -> Style {
        match account_type {
            AccountType::Microsoft => self.microsoft,
            AccountType::Offline => self.offline,
        }
    }
}

impl Default for AccountTypeTheme {
    fn default() -> Self {
        DEFAULT.account_type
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
    pub account_type: AccountTypeTheme,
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
    account_type: AccountTypeTheme {
        microsoft: Style::new().fg(Color::Cyan),
        offline: Style::new().fg(Color::BrightBlack),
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::borrow::Cow;

    use craftport_common::fs::TempDirGuard;
    use owo_colors::OwoColorize;

    #[test]
    fn test_color_to_owo_all_variants() {
        use owo_colors::{AnsiColors, DynColors};

        let cases = [
            (Color::Black, DynColors::Ansi(AnsiColors::Black)),
            (Color::Red, DynColors::Ansi(AnsiColors::Red)),
            (Color::Green, DynColors::Ansi(AnsiColors::Green)),
            (Color::Yellow, DynColors::Ansi(AnsiColors::Yellow)),
            (Color::Blue, DynColors::Ansi(AnsiColors::Blue)),
            (Color::Magenta, DynColors::Ansi(AnsiColors::Magenta)),
            (Color::Cyan, DynColors::Ansi(AnsiColors::Cyan)),
            (Color::White, DynColors::Ansi(AnsiColors::White)),
            (Color::BrightBlack, DynColors::Ansi(AnsiColors::BrightBlack)),
            (Color::BrightRed, DynColors::Ansi(AnsiColors::BrightRed)),
            (Color::BrightGreen, DynColors::Ansi(AnsiColors::BrightGreen)),
            (
                Color::BrightYellow,
                DynColors::Ansi(AnsiColors::BrightYellow),
            ),
            (Color::BrightBlue, DynColors::Ansi(AnsiColors::BrightBlue)),
            (
                Color::BrightMagenta,
                DynColors::Ansi(AnsiColors::BrightMagenta),
            ),
            (Color::BrightCyan, DynColors::Ansi(AnsiColors::BrightCyan)),
            (Color::BrightWhite, DynColors::Ansi(AnsiColors::BrightWhite)),
            (
                Color::Rgb(0x12, 0x34, 0x56),
                DynColors::Rgb(0x12, 0x34, 0x56),
            ),
        ];

        for (color, expected) in cases {
            assert_eq!(color.to_owo(), expected, "failed for {color:?}");
        }
    }

    #[test]
    fn test_color_to_comfy_all_variants() {
        let cases = [
            (Color::Black, comfy_table::Color::Black),
            (Color::Red, comfy_table::Color::DarkRed),
            (Color::Green, comfy_table::Color::DarkGreen),
            (Color::Yellow, comfy_table::Color::DarkYellow),
            (Color::Blue, comfy_table::Color::DarkBlue),
            (Color::Magenta, comfy_table::Color::DarkMagenta),
            (Color::Cyan, comfy_table::Color::DarkCyan),
            (Color::White, comfy_table::Color::Grey),
            (Color::BrightBlack, comfy_table::Color::DarkGrey),
            (Color::BrightRed, comfy_table::Color::Red),
            (Color::BrightGreen, comfy_table::Color::Green),
            (Color::BrightYellow, comfy_table::Color::Yellow),
            (Color::BrightBlue, comfy_table::Color::Blue),
            (Color::BrightMagenta, comfy_table::Color::Magenta),
            (Color::BrightCyan, comfy_table::Color::Cyan),
            (Color::BrightWhite, comfy_table::Color::White),
            (
                Color::Rgb(203, 166, 247),
                comfy_table::Color::Rgb {
                    r: 203,
                    g: 166,
                    b: 247,
                },
            ),
        ];

        for (color, expected) in cases {
            assert_eq!(color.to_comfy(), expected, "failed for {color:?}");
        }
    }

    #[test]
    fn test_color_to_clap_all_variants() {
        use clap::builder::styling::{AnsiColor, Color as ClapColor, RgbColor};

        let cases = [
            (Color::Black, ClapColor::Ansi(AnsiColor::Black)),
            (Color::Red, ClapColor::Ansi(AnsiColor::Red)),
            (Color::Green, ClapColor::Ansi(AnsiColor::Green)),
            (Color::Yellow, ClapColor::Ansi(AnsiColor::Yellow)),
            (Color::Blue, ClapColor::Ansi(AnsiColor::Blue)),
            (Color::Magenta, ClapColor::Ansi(AnsiColor::Magenta)),
            (Color::Cyan, ClapColor::Ansi(AnsiColor::Cyan)),
            (Color::White, ClapColor::Ansi(AnsiColor::White)),
            (Color::BrightBlack, ClapColor::Ansi(AnsiColor::BrightBlack)),
            (Color::BrightRed, ClapColor::Ansi(AnsiColor::BrightRed)),
            (Color::BrightGreen, ClapColor::Ansi(AnsiColor::BrightGreen)),
            (
                Color::BrightYellow,
                ClapColor::Ansi(AnsiColor::BrightYellow),
            ),
            (Color::BrightBlue, ClapColor::Ansi(AnsiColor::BrightBlue)),
            (
                Color::BrightMagenta,
                ClapColor::Ansi(AnsiColor::BrightMagenta),
            ),
            (Color::BrightCyan, ClapColor::Ansi(AnsiColor::BrightCyan)),
            (Color::BrightWhite, ClapColor::Ansi(AnsiColor::BrightWhite)),
            (Color::Rgb(1, 2, 3), ClapColor::Rgb(RgbColor(1, 2, 3))),
        ];

        for (color, expected) in cases {
            assert_eq!(color.to_clap(), expected, "failed for {color:?}");
        }
    }

    #[test]
    fn test_color_to_indicatif_all_variants_and_rgb_quantization() {
        let ansi_cases = [
            (Color::Black, "black"),
            (Color::Red, "red"),
            (Color::Green, "green"),
            (Color::Yellow, "yellow"),
            (Color::Blue, "blue"),
            (Color::Magenta, "magenta"),
            (Color::Cyan, "cyan"),
            (Color::White, "white"),
            (Color::BrightBlack, "black.bright"),
            (Color::BrightRed, "red.bright"),
            (Color::BrightGreen, "green.bright"),
            (Color::BrightYellow, "yellow.bright"),
            (Color::BrightBlue, "blue.bright"),
            (Color::BrightMagenta, "magenta.bright"),
            (Color::BrightCyan, "cyan.bright"),
            (Color::BrightWhite, "white.bright"),
        ];

        for (color, expected) in ansi_cases {
            let actual = color.to_indicatif();
            assert!(
                matches!(actual, Cow::Borrowed(_)),
                "ANSI color {color:?} should borrow static str"
            );
            assert_eq!(actual.as_ref(), expected, "failed for {color:?}");
        }

        let rgb_cases = [
            (Color::Rgb(0, 0, 0), "16"),
            (Color::Rgb(255, 255, 255), "231"),
            (Color::Rgb(255, 0, 0), "196"),
            (Color::Rgb(0, 255, 0), "46"),
            (Color::Rgb(0, 0, 255), "21"),
            // Rounding check: 254 -> 5, 128 -> 3, 1 -> 0 => 16 + 180 + 18 + 0 = 214
            (Color::Rgb(254, 128, 1), "214"),
        ];

        for (color, expected) in rgb_cases {
            let actual = color.to_indicatif();
            assert!(
                matches!(actual, Cow::Owned(_)),
                "RGB color {color:?} should return owned 256-color index"
            );
            assert_eq!(actual.as_ref(), expected, "failed for {color:?}");
        }
    }

    #[test]
    fn test_color_display_from_str_and_serde() {
        #[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
        struct Wrapper {
            color: Color,
        }

        let roundtrip_cases = [
            (Color::Black, "black"),
            (Color::Red, "red"),
            (Color::Green, "green"),
            (Color::Yellow, "yellow"),
            (Color::Blue, "blue"),
            (Color::Magenta, "magenta"),
            (Color::Cyan, "cyan"),
            (Color::White, "white"),
            (Color::BrightBlack, "bright-black"),
            (Color::BrightRed, "bright-red"),
            (Color::BrightGreen, "bright-green"),
            (Color::BrightYellow, "bright-yellow"),
            (Color::BrightBlue, "bright-blue"),
            (Color::BrightMagenta, "bright-magenta"),
            (Color::BrightCyan, "bright-cyan"),
            (Color::BrightWhite, "bright-white"),
            (Color::Rgb(0, 0, 0), "#000000"),
            (Color::Rgb(0x0a, 0xbc, 0x0f), "#0abc0f"),
            (Color::Rgb(255, 255, 255), "#ffffff"),
        ];

        for (color, expected_str) in roundtrip_cases {
            assert_eq!(color.to_string(), expected_str);
            assert_eq!(expected_str.parse::<Color>(), Ok(color));

            let serialized =
                toml::to_string(&Wrapper { color }).expect("color wrapper should serialize");
            assert!(
                serialized.contains(&format!("color = \"{expected_str}\"")),
                "unexpected TOML for {color:?}: {serialized}"
            );
            let parsed: Wrapper =
                toml::from_str(&serialized).expect("color wrapper should deserialize");
            assert_eq!(parsed.color, color);
        }

        // Case-insensitive, whitespace-tolerant, underscore and hyphen accepted.
        let alias_cases = [
            ("  CYAN  ", Color::Cyan),
            ("Bright_Green", Color::BrightGreen),
            ("BRIGHT-BLACK", Color::BrightBlack),
            ("bright_white", Color::BrightWhite),
            (" #CBA6F7 ", Color::Rgb(0xcb, 0xa6, 0xf7)),
            ("#00aAfF", Color::Rgb(0x00, 0xaa, 0xff)),
        ];
        for (raw, expected) in alias_cases {
            assert_eq!(
                raw.parse::<Color>().expect("valid alias should parse"),
                expected,
                "failed for '{raw}'"
            );
        }

        // Invalid strings (including 6-byte non-ASCII UTF-8) must return Err, never panic.
        for invalid in [
            "", "   ", "purple", "#", "#fff", "#1234567", "#gggggg", "#12345z", "#你好",
        ] {
            assert!(
                invalid.parse::<Color>().is_err(),
                "expected '{invalid}' to fail parsing"
            );
            let toml_input = format!("color = \"{invalid}\"");
            assert!(
                toml::from_str::<Wrapper>(&toml_input).is_err(),
                "expected TOML '{toml_input}' to fail deserialization"
            );
        }
    }

    #[test]
    fn test_style_builders_and_backend_conversions() {
        assert_eq!(Style::new(), Style::default());
        assert_eq!(
            Style::new(),
            Style {
                fg: None,
                bold: false,
                dim: false,
            }
        );

        let fancy = Style::new().fg(Color::BrightCyan).bold().dim();
        assert_eq!(fancy.fg, Some(Color::BrightCyan));
        assert!(fancy.bold);
        assert!(fancy.dim);

        // owo-colors backend
        assert_eq!("plain".style(Style::new().to_owo()).to_string(), "plain");
        let owo_bold = "b".style(Style::new().bold().to_owo()).to_string();
        assert!(owo_bold.contains("\x1b[") && owo_bold.contains('1'));
        let owo_dim = "d".style(Style::new().dim().to_owo()).to_string();
        assert!(owo_dim.contains("\x1b[") && owo_dim.contains('2'));
        let owo_rgb = "r"
            .style(Style::new().fg(Color::Rgb(10, 20, 30)).to_owo())
            .to_string();
        assert!(
            owo_rgb.contains("38;2;10;20;30"),
            "expected truecolor escape, got: {owo_rgb:?}"
        );

        // comfy-table backend
        let render_cell = |style: Style| {
            let mut table = comfy_table::Table::new();
            table.enforce_styling();
            table.add_row([style.apply_to_cell(comfy_table::Cell::new("x"))]);
            table.to_string()
        };
        assert!(!render_cell(Style::new()).contains("\x1b["));
        let comfy_styled = render_cell(Style::new().fg(Color::Green).bold().dim());
        assert!(
            comfy_styled.contains("\x1b["),
            "expected ANSI styling in cell: {comfy_styled:?}"
        );
        let comfy_rgb = render_cell(Style::new().fg(Color::Rgb(1, 2, 3)));
        assert!(
            comfy_rgb.contains("38;2;1;2;3"),
            "expected RGB escape in cell: {comfy_rgb:?}"
        );

        // clap backend
        use clap::builder::styling::{AnsiColor, Color as ClapColor, Effects};
        let clap_plain = Style::new().to_clap();
        assert_eq!(clap_plain.get_fg_color(), None);
        assert_eq!(clap_plain.get_effects(), Effects::new());

        let clap_fancy = fancy.to_clap();
        assert_eq!(
            clap_fancy.get_fg_color(),
            Some(ClapColor::Ansi(AnsiColor::BrightCyan))
        );
        assert!(clap_fancy.get_effects().contains(Effects::BOLD));
        assert!(clap_fancy.get_effects().contains(Effects::DIMMED));

        // indicatif backend
        assert_eq!(Style::new().to_indicatif(), "");
        assert_eq!(Style::new().dim().to_indicatif(), "dim");
        assert_eq!(Style::new().bold().to_indicatif(), "bold");
        assert_eq!(Style::new().fg(Color::Cyan).to_indicatif(), "cyan");
        assert_eq!(fancy.to_indicatif(), "cyan.bright.bold.dim");
        assert!(
            indicatif::ProgressStyle::with_template(&format!(
                "{{spinner:.{}}} {{msg}}",
                fancy.to_indicatif()
            ))
            .is_ok()
        );
    }

    #[test]
    fn test_style_toml_skips_default_fields() {
        #[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
        struct StylesDoc {
            plain: Style,
            dim_only: Style,
            colored_bold: Style,
        }

        let doc = StylesDoc {
            plain: Style::new(),
            dim_only: Style::new().dim(),
            colored_bold: Style::new().fg(Color::Cyan).bold(),
        };

        let rendered = toml::to_string_pretty(&doc).expect("styles should serialize");
        assert!(
            !rendered.contains("bold = false") && !rendered.contains("dim = false"),
            "false boolean flags should be omitted:\n{rendered}"
        );
        assert!(rendered.contains("fg = \"cyan\""));
        assert!(rendered.contains("bold = true"));
        assert!(rendered.contains("dim = true"));

        let parsed: StylesDoc = toml::from_str(&rendered).expect("styles should deserialize");
        assert_eq!(parsed, doc);
    }

    #[test]
    fn test_defaults_loader_lookup_and_clap_styles() {
        assert_eq!(Theme::default(), DEFAULT);
        assert_eq!(ProgressTheme::default(), DEFAULT.progress);
        assert_eq!(LoaderTheme::default(), DEFAULT.loader);
        assert_eq!(HelpTheme::default(), DEFAULT.help);
        assert_eq!(AccountTypeTheme::default(), DEFAULT.account_type);

        let custom_account_types = AccountTypeTheme {
            microsoft: Style::new().fg(Color::BrightBlue).bold(),
            offline: Style::new().fg(Color::White).dim(),
        };
        assert_eq!(
            custom_account_types.get(AccountType::Microsoft),
            custom_account_types.microsoft
        );
        assert_eq!(
            custom_account_types.get(AccountType::Offline),
            custom_account_types.offline
        );

        let custom_loaders = LoaderTheme {
            vanilla: Style::new().fg(Color::White),
            fabric: Style::new().fg(Color::BrightGreen),
            forge: Style::new().fg(Color::BrightYellow),
            neoforge: Style::new().fg(Color::BrightRed),
            quilt: Style::new().fg(Color::Rgb(0x91, 0x41, 0xac)),
        };
        assert_eq!(
            custom_loaders.get(ModLoader::Vanilla),
            custom_loaders.vanilla
        );
        assert_eq!(custom_loaders.get(ModLoader::Fabric), custom_loaders.fabric);
        assert_eq!(custom_loaders.get(ModLoader::Forge), custom_loaders.forge);
        assert_eq!(
            custom_loaders.get(ModLoader::NeoForge),
            custom_loaders.neoforge
        );
        assert_eq!(custom_loaders.get(ModLoader::Quilt), custom_loaders.quilt);

        let custom_theme = Theme {
            help: HelpTheme {
                header: Style::new().fg(Color::Red).bold(),
                usage: Style::new().fg(Color::Green),
                literal: Style::new().fg(Color::Blue).bold(),
                placeholder: Style::new().fg(Color::Yellow).dim(),
                valid: Style::new().fg(Color::Cyan),
                invalid: Style::new().fg(Color::Magenta).bold(),
                error: Style::new().fg(Color::Rgb(255, 85, 85)).bold(),
            },
            ..DEFAULT
        };
        let styles = custom_theme.clap_styles();
        assert_eq!(*styles.get_header(), custom_theme.help.header.to_clap());
        assert_eq!(*styles.get_usage(), custom_theme.help.usage.to_clap());
        assert_eq!(*styles.get_literal(), custom_theme.help.literal.to_clap());
        assert_eq!(
            *styles.get_placeholder(),
            custom_theme.help.placeholder.to_clap()
        );
        assert_eq!(*styles.get_valid(), custom_theme.help.valid.to_clap());
        assert_eq!(*styles.get_invalid(), custom_theme.help.invalid.to_clap());
        assert_eq!(*styles.get_error(), custom_theme.help.error.to_clap());
    }

    #[test]
    fn test_theme_save_load_or_default_partial_override_and_errors() {
        let temp =
            TempDirGuard::create_in_temp("cli_theme_io").expect("failed to create temp test dir");

        // Missing file creates default TOML and returns DEFAULT.
        let default_path = temp.path().join("nested").join("cli-theme.toml");
        assert!(!default_path.exists());
        let loaded_default = Theme::load_or_default(&default_path)
            .expect("missing theme file should initialize default");
        assert_eq!(loaded_default, DEFAULT);
        assert!(default_path.exists());

        let reloaded_default =
            Theme::load_or_default(&default_path).expect("saved default theme should reload");
        assert_eq!(reloaded_default, DEFAULT);

        // Full custom theme roundtrip (including RGB values).
        let custom_path = temp.path().join("custom-theme.toml");
        let mut custom = DEFAULT;
        custom.title = Style::new().fg(Color::Rgb(0x89, 0xb4, 0xfa)).bold();
        custom.loader.quilt = Style::new().fg(Color::Rgb(0xcb, 0xa6, 0xf7));
        custom.progress.spinner = Style::new().fg(Color::BrightYellow);
        custom.account_type.microsoft = Style::new().fg(Color::Rgb(0x89, 0xdc, 0xeb)).bold();
        custom.save(&custom_path).expect("custom theme should save");

        let reloaded_custom =
            Theme::load_or_default(&custom_path).expect("custom theme should load");
        assert_eq!(reloaded_custom, custom);

        // Partial override preserves DEFAULT values for all omitted fields and sub-fields.
        let partial_path = temp.path().join("partial-theme.toml");
        std::fs::write(
            &partial_path,
            r##"
[title]
fg = "#cba6f7"
bold = true

[loader.quilt]
fg = "#f38ba8"

[progress.spinner]
fg = "bright_yellow"

[account_type.microsoft]
fg = "#89dceb"
"##,
        )
        .expect("failed to write partial theme");
        let partial = Theme::load_or_default(&partial_path).expect("partial theme should load");
        assert_eq!(
            partial.title,
            Style::new().fg(Color::Rgb(0xcb, 0xa6, 0xf7)).bold()
        );
        assert_eq!(
            partial.loader.quilt,
            Style::new().fg(Color::Rgb(0xf3, 0x8b, 0xa8))
        );
        assert_eq!(
            partial.progress.spinner,
            Style::new().fg(Color::BrightYellow)
        );
        assert_eq!(
            partial.account_type.microsoft,
            Style::new().fg(Color::Rgb(0x89, 0xdc, 0xeb))
        );
        // Unspecified fields in the same sub-tables and top-level must retain DEFAULT.
        assert_eq!(partial.account_type.offline, DEFAULT.account_type.offline);
        assert_eq!(partial.loader.fabric, DEFAULT.loader.fabric);
        assert_eq!(partial.loader.forge, DEFAULT.loader.forge);
        assert_eq!(partial.loader.vanilla, DEFAULT.loader.vanilla);
        assert_eq!(partial.loader.neoforge, DEFAULT.loader.neoforge);
        assert_eq!(partial.progress.bar_filled, DEFAULT.progress.bar_filled);
        assert_eq!(
            partial.progress.bar_remaining,
            DEFAULT.progress.bar_remaining
        );
        assert_eq!(partial.help, DEFAULT.help);
        assert_eq!(partial.ok, DEFAULT.ok);
        assert_eq!(partial.error, DEFAULT.error);

        // Invalid TOML syntax and invalid color names return Err.
        let bad_syntax_path = temp.path().join("bad-syntax.toml");
        std::fs::write(&bad_syntax_path, "not [ valid [[ toml").expect("write bad syntax");
        assert!(Theme::load_or_default(&bad_syntax_path).is_err());

        let bad_color_path = temp.path().join("bad-color.toml");
        std::fs::write(&bad_color_path, "[title]\nfg = \"not-a-color\"\n")
            .expect("write bad color");
        assert!(Theme::load_or_default(&bad_color_path).is_err());
    }

    #[test]
    fn test_current_and_init_in_isolated_subprocess() {
        const ENV_VAR: &str = "CRAFTPORT_CLI_THEME_CURRENT_TEST_CHILD";
        if std::env::var(ENV_VAR).ok().as_deref() == Some("1") {
            assert_eq!(*current(), DEFAULT);

            let first = Theme {
                title: Style::new().fg(Color::Rgb(0x11, 0x22, 0x33)).bold(),
                ..DEFAULT
            };
            init(first);
            assert_eq!(*current(), first);

            // Subsequent init calls must be ignored by OnceLock.
            let second = Theme {
                title: Style::new().fg(Color::Red),
                ..DEFAULT
            };
            init(second);
            assert_eq!(*current(), first);
            return;
        }

        craftport_common::test_util::run_in_isolated_subprocess_with_env(
            "theme::tests::test_current_and_init_in_isolated_subprocess",
            ENV_VAR,
            &[(ENV_VAR, "1")],
            &[],
        );
    }
}
