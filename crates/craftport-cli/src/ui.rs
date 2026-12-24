// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::Duration;

use indicatif::{ProgressBar, ProgressStyle};
use owo_colors::{OwoColorize, Stream, Style};

/// Braille dots, pretty cool.
pub fn spinner_style() -> ProgressStyle {
    ProgressStyle::with_template("{spinner:.cyan} {msg}")
        .unwrap_or_else(|_| ProgressStyle::default_spinner())
        .tick_strings(&["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏", "✓"])
}

pub fn download_bar_style(has_bytes: bool) -> ProgressStyle {
    let tpl = if has_bytes {
        "{spinner:.cyan} [{wide_bar:.cyan/dim}] {bytes}/{total_bytes} ({bytes_per_sec} · {msg})"
    } else {
        "{spinner:.cyan} [{wide_bar:.cyan/dim}] {pos}/{len} ({msg})"
    };
    ProgressStyle::with_template(tpl)
        .unwrap_or_else(|_| ProgressStyle::default_bar())
        .tick_strings(&["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏", "✓"])
        .progress_chars("━╸─")
}

pub fn new_spinner(msg: impl Into<String>) -> ProgressBar {
    let pb = ProgressBar::new_spinner();
    pb.set_style(spinner_style());
    pb.enable_steady_tick(Duration::from_millis(80));
    pb.set_message(msg.into());
    pb
}

pub fn format_kv(label: &str, value: &str, detail: Option<&str>) -> String {
    let key = format!("{label}:");
    let key_styled = key.if_supports_color(Stream::Stderr, |t| t.dimmed());
    let val_styled = value.if_supports_color(Stream::Stderr, |t| t.bold());
    match detail {
        Some(d) => format!(
            "  {key_styled} {val_styled} {}",
            format!("({d})").if_supports_color(Stream::Stderr, |t| t.dimmed())
        ),
        None => format!("  {key_styled} {val_styled}"),
    }
}

pub fn format_ok(msg: &str) -> String {
    format!(
        "{} {msg}",
        "✓".if_supports_color(Stream::Stderr, |t| t.style(Style::new().green().bold()))
    )
}
pub fn format_warn(msg: &str) -> String {
    format!(
        "{} {msg}",
        "▲".if_supports_color(Stream::Stderr, |t| t.style(Style::new().yellow().bold()))
    )
}

pub fn format_err(msg: &str) -> String {
    format!(
        "{} {msg}",
        "✗".if_supports_color(Stream::Stderr, |t| t.style(Style::new().red().bold()))
    )
}

pub fn print_ok(msg: &str) {
    eprintln!("{}", format_ok(msg));
}

pub fn print_warn(msg: &str) {
    eprintln!("{}", format_warn(msg));
}

pub fn print_err(msg: &str) {
    eprintln!("{}", format_err(msg));
}
