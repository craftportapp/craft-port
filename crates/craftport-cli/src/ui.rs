// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::{io::Write, time::Duration};

use comfy_table::{Cell, ContentArrangement, Table, presets};
use craftport_core::ModLoader;
use indicatif::{ProgressBar, ProgressStyle};
use owo_colors::{OwoColorize, Stream, Style};

const STYLE_TITLE: Style = Style::new().cyan().bold();
const STYLE_SECTION: Style = Style::new().green().bold();
const STYLE_OK: Style = Style::new().green().bold();
const STYLE_WARN: Style = Style::new().yellow().bold();
const STYLE_ERR: Style = Style::new().red().bold();
const STYLE_TAG: Style = Style::new().magenta(); // color5 is the tertiary color in many terminal color schemes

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
        "✓".if_supports_color(Stream::Stderr, |t| t.style(STYLE_OK))
    )
}
pub fn format_warn(msg: &str) -> String {
    format!(
        "{} {msg}",
        "▲".if_supports_color(Stream::Stderr, |t| t.style(STYLE_WARN))
    )
}

pub fn format_err(msg: &str) -> String {
    format!(
        "{} {msg}",
        "✗".if_supports_color(Stream::Stderr, |t| t.style(STYLE_ERR))
    )
}

pub fn format_title(text: &str) -> String {
    text.if_supports_color(Stream::Stderr, |t| t.style(STYLE_TITLE))
        .to_string()
}

pub fn format_section(text: &str) -> String {
    text.if_supports_color(Stream::Stderr, |t| t.style(STYLE_SECTION))
        .to_string()
}

pub fn format_active_badge(text: &str) -> String {
    format!("({text})")
        .if_supports_color(Stream::Stderr, |t| t.style(STYLE_OK))
        .to_string()
}

pub fn format_tag_badge(text: &str) -> String {
    format!("({text})")
        .if_supports_color(Stream::Stderr, |t| t.style(STYLE_TAG))
        .to_string()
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
    let cell = Cell::new(text);
    if console::colors_enabled_stderr() {
        cell.fg(comfy_table::Color::Cyan)
            .add_attribute(comfy_table::Attribute::Bold)
    } else {
        cell
    }
}

pub fn table_active_marker(active: bool) -> Cell {
    let cell = Cell::new(if active { "*" } else { "" });
    if active && console::colors_enabled_stderr() {
        cell.fg(comfy_table::Color::Green)
            .add_attribute(comfy_table::Attribute::Bold)
    } else {
        cell
    }
}

pub fn table_cell(text: &str, emphasize: bool) -> Cell {
    let cell = Cell::new(text);
    if emphasize && console::colors_enabled_stderr() {
        cell.add_attribute(comfy_table::Attribute::Bold)
    } else {
        cell
    }
}

pub fn table_loader_cell(loader: ModLoader) -> Cell {
    let cell = Cell::new(loader.label());
    if !console::colors_enabled_stderr() {
        return cell;
    }
    let color = match loader {
        ModLoader::Vanilla => comfy_table::Color::DarkGrey,
        ModLoader::Fabric => comfy_table::Color::Green,
        ModLoader::Forge => comfy_table::Color::Yellow,
        ModLoader::NeoForge => comfy_table::Color::Red,
        ModLoader::Quilt => comfy_table::Color::Magenta,
    };
    cell.fg(color)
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
