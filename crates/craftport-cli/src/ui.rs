// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::{io::Write, time::Duration};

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

pub fn write_stdout(text: &str) -> anyhow::Result<()> {
    match writeln!(std::io::stdout().lock(), "{text}") {
        Ok(()) => Ok(()),
        // Rust is so safe it even protects us from the dangerous expectation
        // that piping output to `head` should just exit normally.
        Err(err) if err.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Err(err) => Err(err.into()),
    }
}

pub fn write_stderr(text: &str) {
    let _ = writeln!(std::io::stderr().lock(), "{text}");
}

pub fn print_error(json: bool, msg: &str) {
    if json {
        let payload = serde_json::json!({ "error": msg });
        // Write JSON errors to stderr so stdout stays clean for pipes
        write_stderr(&payload.to_string());
    } else {
        write_stderr(&format_err(msg));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_kv_with_and_without_detail() {
        let plain = format_kv("Instance", "Survival", None);
        assert!(plain.contains("Instance:"));
        assert!(plain.contains("Survival"));
        assert!(!plain.contains('('));

        let detailed = format_kv("Instance", "Survival", Some("1.21.4 · Fabric"));
        assert!(detailed.contains("Instance:"));
        assert!(detailed.contains("Survival"));
        assert!(detailed.contains("(1.21.4 · Fabric)"));
    }

    #[test]
    fn test_format_status_helpers_include_symbols_and_messages() {
        let ok = format_ok("Minecraft started");
        assert!(ok.contains('✓') && ok.contains("Minecraft started"));

        let warn = format_warn("Fallback Java");
        assert!(warn.contains('▲') && warn.contains("Fallback Java"));

        let err = format_err("Launch failed");
        assert!(err.contains('✗') && err.contains("Launch failed"));
    }

    #[test]
    fn test_progress_styles_and_spinner_construct() {
        let _ = spinner_style();
        let _ = download_bar_style(true);
        let _ = download_bar_style(false);

        let pb = new_spinner("Loading...");
        assert_eq!(pb.message(), "Loading...");
        pb.finish_and_clear();
    }
}
