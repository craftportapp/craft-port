// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::{io::Write, time::Duration};

use comfy_table::{Cell, ContentArrangement, Table, presets};
use craftport_core::ModLoader;
use indicatif::{ProgressBar, ProgressStyle};
use owo_colors::{OwoColorize, Stream};

use crate::theme;

fn paint_stderr(text: &str, style: theme::Style) -> String {
    text.if_supports_color(Stream::Stderr, |t| t.style(style.to_owo()))
        .to_string()
}

fn styled_cell(text: &str, style: theme::Style) -> Cell {
    let mut cell = Cell::new(text);
    if console::colors_enabled_stderr() {
        cell = style.apply_to_cell(cell);
    }
    cell
}

/// Braille dots, pretty cool.
pub fn spinner_style() -> ProgressStyle {
    let spinner = theme::current().progress.spinner.to_indicatif();
    let tpl = format!("{{spinner:.{spinner}}} {{msg}}");
    ProgressStyle::with_template(&tpl)
        .unwrap_or_else(|_| ProgressStyle::default_spinner())
        .tick_strings(&["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏", "✓"])
}

pub fn download_bar_style(has_bytes: bool) -> ProgressStyle {
    let p = &theme::current().progress;
    let spinner = p.spinner.to_indicatif();
    let filled = p.bar_filled.to_indicatif();
    let remaining = p.bar_remaining.to_indicatif();

    let tpl = if has_bytes {
        format!(
            "{{spinner:.{spinner}}} [{{wide_bar:.{filled}/{remaining}}}] {{bytes}}/{{total_bytes}} ({{bytes_per_sec}} · {{msg}})"
        )
    } else {
        format!(
            "{{spinner:.{spinner}}} [{{wide_bar:.{filled}/{remaining}}}] {{pos}}/{{len}} ({{msg}})"
        )
    };
    ProgressStyle::with_template(&tpl)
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
    let key_styled = paint_stderr(&key, theme::current().muted);
    let val_styled = paint_stderr(value, theme::current().emphasis);
    match detail {
        Some(d) => format!(
            "  {key_styled} {val_styled} {}",
            paint_stderr(&format!("({d})"), theme::current().muted)
        ),
        None => format!("  {key_styled} {val_styled}"),
    }
}

pub fn format_ok(msg: &str) -> String {
    format!("{} {msg}", paint_stderr("✓", theme::current().ok))
}
pub fn format_warn(msg: &str) -> String {
    format!("{} {msg}", paint_stderr("▲", theme::current().warn))
}

pub fn format_err(msg: &str) -> String {
    format!("{} {msg}", paint_stderr("✗", theme::current().error))
}

pub fn format_title(text: &str) -> String {
    paint_stderr(text, theme::current().title)
}

pub fn format_section(text: &str) -> String {
    paint_stderr(text, theme::current().section)
}

pub fn format_active_badge(text: &str) -> String {
    paint_stderr(&format!("({text})"), theme::current().active)
}

pub fn format_tag_badge(text: &str) -> String {
    paint_stderr(&format!("({text})"), theme::current().tag)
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

pub fn new_table() -> Table {
    let mut table = Table::new();
    table
        .load_style(presets::UTF8_BORDERS_ONLY.with_rounded_corners())
        .set_content_arrangement(ContentArrangement::Dynamic);
    if console::colors_enabled_stderr() {
        table.enforce_styling();
    }
    table
}

pub fn table_header(text: &str) -> Cell {
    styled_cell(text, theme::current().table_header)
}

pub fn table_active_marker(active: bool) -> Cell {
    if active {
        styled_cell("*", theme::current().active)
    } else {
        Cell::new("")
    }
}

pub fn table_cell(text: &str, emphasize: bool) -> Cell {
    if emphasize {
        styled_cell(text, theme::current().emphasis)
    } else {
        Cell::new(text)
    }
}

pub fn table_loader_cell(loader: ModLoader) -> Cell {
    let style = theme::current().loader.get(loader);
    styled_cell(loader.label(), style)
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

    #[test]
    fn test_format_title_section_and_badges() {
        assert!(format_title("Survival").contains("Survival"));
        assert!(format_section("Settings").contains("Settings"));

        let active = format_active_badge("active");
        assert!(active.contains("(active)"), "got: {active:?}");

        let tag = format_tag_badge("modpack");
        assert!(tag.contains("(modpack)"), "got: {tag:?}");
    }

    #[test]
    fn test_print_error_json_and_plain_modes() {
        const ENV_VAR: &str = "CRAFTPORT_CLI_UI_PRINT_ERROR_TEST_MODE";
        match std::env::var(ENV_VAR).ok().as_deref() {
            Some("json") => {
                print_error(true, "Something \"quoted\" failed");
                return;
            }
            Some("plain") => {
                crate::cli::ColorChoice::Never.apply();
                print_error(false, "Plain failure");
                return;
            }
            Some(other) => panic!("unexpected {ENV_VAR} value: {other}"),
            None => {}
        }

        let json_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            "ui::tests::test_print_error_json_and_plain_modes",
            ENV_VAR,
            &[(ENV_VAR, "json")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let json_stderr = String::from_utf8_lossy(&json_out.stderr);
        let parsed: serde_json::Value = serde_json::from_str(json_stderr.trim())
            .unwrap_or_else(|err| panic!("expected JSON error on stderr: {err}\n{json_stderr}"));
        assert_eq!(parsed["error"], "Something \"quoted\" failed");

        let plain_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            "ui::tests::test_print_error_json_and_plain_modes",
            ENV_VAR,
            &[(ENV_VAR, "plain")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let plain_stderr = String::from_utf8_lossy(&plain_out.stderr);
        assert!(
            plain_stderr.contains('✗') && plain_stderr.contains("Plain failure"),
            "expected formatted error on stderr, got:\n{plain_stderr}"
        );
        assert!(
            !plain_stderr.contains('\x1b'),
            "ColorChoice::Never should not emit ANSI codes, got:\n{plain_stderr}"
        );
    }

    #[test]
    fn test_table_helpers_respect_stderr_color_choice() {
        const ENV_VAR: &str = "CRAFTPORT_CLI_UI_TABLE_COLOR_TEST_MODE";
        match std::env::var(ENV_VAR).ok().as_deref() {
            Some("always") | Some("never") => {
                let expect_ansi = std::env::var(ENV_VAR).ok().as_deref() == Some("always");
                if expect_ansi {
                    crate::cli::ColorChoice::Always.apply();
                } else {
                    crate::cli::ColorChoice::Never.apply();
                }

                let mut table = new_table();
                table.set_header([
                    table_cell("", false),
                    table_header("Name"),
                    table_header("Loader"),
                ]);
                for (idx, loader) in [
                    ModLoader::Vanilla,
                    ModLoader::Fabric,
                    ModLoader::Forge,
                    ModLoader::NeoForge,
                    ModLoader::Quilt,
                ]
                .into_iter()
                .enumerate()
                {
                    let active = idx == 0;
                    table.add_row([
                        table_active_marker(active),
                        table_cell(&format!("inst-{idx}"), active),
                        table_loader_cell(loader),
                    ]);
                }

                let rendered = table.to_string();
                assert!(rendered.contains("Name") && rendered.contains("Loader"));
                assert!(rendered.contains('*'));
                for label in ["Vanilla", "Fabric", "Forge", "NeoForge", "Quilt"] {
                    assert!(rendered.contains(label), "missing loader label {label}");
                }
                assert_eq!(
                    rendered.contains("\x1b["),
                    expect_ansi,
                    "unexpected ANSI presence (expected={expect_ansi}):\n{rendered}"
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
                "ui::tests::test_table_helpers_respect_stderr_color_choice",
                ENV_VAR,
                &[(ENV_VAR, mode), extra_env],
                &["NO_COLOR", "CLICOLOR", "CLICOLOR_FORCE", "FORCE_COLOR"],
            );
        }
    }
}
