// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;

use anyhow::bail;
use comfy_table::{Attribute, Cell, Color, ContentArrangement, Table, presets};
use craftport_core::{
    CoreError, Instance, InstanceConfig, InstanceManager, ModLoader, manual, mods,
};
use craftport_i18n::{LocalizedResultExt, t};
use craftport_minecraft::VersionType;
use owo_colors::{OwoColorize, Stream, Style};
use serde::Serialize;

use crate::{
    cli::{
        ActiveArgs, DeleteArgs, InfoArgs, InstanceArgs, InstanceCommand, ListArgs, PathArgs,
        PathKind, RenameArgs,
    },
    commands::CliContext,
};

pub(crate) fn resolve_instance(
    mgr: &InstanceManager,
    query: Option<&str>,
    ctx: &CliContext,
) -> anyhow::Result<Instance> {
    let Some(query) = query else {
        if !ctx.interactive {
            bail!(t!(
                "cli-launch-error-instance-required",
                "Instance ID or name is required in non-interactive mode"
            ));
        }

        let instances = mgr.sorted_instances();
        if instances.is_empty() {
            bail!(t!("cli-launch-error-no-instances", "No instances found"));
        }

        ctx.mark_prompt_open();
        let mut prompt = cliclack::select(t!("cli-launch-prompt-instance", "Select an instance"))
            .filter_mode()
            .max_rows(10);

        for inst in &instances {
            let hint = match inst.config.mod_loader {
                ModLoader::Vanilla => inst.config.game_version.clone(),
                loader => format!("{} · {}", inst.config.game_version, loader.label()),
            };
            prompt = prompt.item(inst.id().to_owned(), &inst.config.name, hint);
        }

        let selected_id = prompt.interact()?;
        return mgr.instance(&selected_id).cloned().ok_or_else(|| {
            anyhow::anyhow!(t!(
                "cli-launch-error-instance-not-found",
                "Instance '{query}' not found",
                query = selected_id
            ))
        });
    };

    // Return immediately if matched by ID (ID is unique)
    if let Some(inst) = mgr.instance(query) {
        return Ok(inst.clone());
    }

    let matches: Vec<&Instance> = mgr
        .sorted_instances()
        .into_iter()
        .filter(|inst| inst.config.name.eq_ignore_ascii_case(query))
        .collect();

    // Also treat as a direct match if there is a unique name
    match matches.as_slice() {
        [] => bail!(t!(
            "cli-launch-error-instance-not-found",
            "Instance '{query}' not found",
            query = query
        )),
        [single] => Ok((*single).clone()),
        multiple => {
            let ids = multiple
                .iter()
                .map(|inst| inst.id())
                .collect::<Vec<_>>()
                .join(", ");
            bail!(t!(
                "cli-launch-error-instance-ambiguous",
                "Multiple instances match '{query}'; specify one of these IDs: {ids}",
                query = query,
                ids = ids
            ))
        }
    }
}

#[derive(Debug, Serialize)]
struct PathOutput {
    id: String,
    kind: PathKind,
    path: PathBuf,
}

pub fn run_path(ctx: &CliContext, args: &PathArgs) -> anyhow::Result<()> {
    let mgr = InstanceManager::load(ctx.dirs.versions_dir(), ctx.dirs.config_dir().to_path_buf())
        .localize()?;
    let instance = resolve_instance(&mgr, args.instance.as_deref(), ctx)?;

    let (path, is_dir) = match args.kind {
        PathKind::Root => (instance.game_dir().to_path_buf(), true),
        PathKind::Saves => (instance.saves_dir(), true),
        PathKind::Mods => (instance.mods_dir(), true),
        PathKind::Resourcepacks => (instance.resourcepacks_dir(), true),
        PathKind::Shaderpacks => (instance.shaderpacks_dir(), true),
        PathKind::Schematics => (instance.schematics_dir(), true),
        PathKind::Screenshots => (instance.screenshots_dir(), true),
        PathKind::Logs => (instance.logs_dir(), true),
        PathKind::Natives => (instance.natives_dir(), true),
        PathKind::Config => (instance.config_file(), false),
    };

    if args.ensure {
        let dir = if is_dir {
            Some(path.as_path())
        } else {
            path.parent()
        };
        if let Some(dir) = dir {
            std::fs::create_dir_all(dir)
                .map_err(|source| CoreError::Io {
                    path: dir.to_path_buf(),
                    source,
                })
                .localize()?;
        }
    }

    let output = PathOutput {
        id: instance.id().to_owned(),
        kind: args.kind,
        path: path.clone(),
    };

    ctx.output(&output, || ctx.write_stdout(&path.display().to_string()))
}

#[derive(Debug, Serialize)]
struct ActiveOutput {
    id: String,
    name: String,
}

pub fn run_active(ctx: &CliContext, args: &ActiveArgs) -> anyhow::Result<()> {
    let mut mgr =
        InstanceManager::load(ctx.dirs.versions_dir(), ctx.dirs.config_dir().to_path_buf())
            .localize()?;
    if let Some(query) = args.instance.as_deref() {
        let instance = resolve_instance(&mgr, Some(query), ctx)?;
        mgr.set_active_instance(instance.id()).localize()?;
        mgr.save().localize()?;

        let output = ActiveOutput {
            id: instance.id().to_owned(),
            name: instance.config.name.clone(),
        };
        return ctx.output(&output, || {
            ctx.print_ok(&t!(
                "cli-instance-active-set",
                "Active instance set to {name} ({id})",
                name = output.name,
                id = output.id
            ));
            Ok(())
        });
    }

    let output = mgr.active_instance().map(|inst| ActiveOutput {
        id: inst.id().to_owned(),
        name: inst.config.name.clone(),
    });

    ctx.output(&output, || {
        match &output {
            Some(active) => ctx.print_kv(
                &t!("cli-instance-label-active", "Active instance"),
                &active.name,
                Some(&active.id),
            ),
            None => ctx.print_warn(&t!(
                "cli-instance-active-none",
                "No active instance selected"
            )),
        }
        Ok(())
    })
}

#[derive(Serialize)]
struct RenameOutput {
    id: String,
    old_name: String,
    name: String,
}

pub fn run_rename(ctx: &CliContext, args: &RenameArgs) -> anyhow::Result<()> {
    let mgr = InstanceManager::load(ctx.dirs.versions_dir(), ctx.dirs.config_dir().to_path_buf())
        .localize()?;

    let mut instance = resolve_instance(&mgr, Some(&args.instance), ctx)?;

    InstanceConfig::validate_instance_name(&args.name).localize()?;

    let old_name = instance.config.name.clone();
    let new_name = args.name.trim().to_owned();
    instance.config.name = new_name.clone();
    instance.save_config().localize()?;

    let output = RenameOutput {
        id: instance.id().to_owned(),
        old_name,
        name: new_name,
    };

    ctx.output(&output, || {
        ctx.print_ok(&t!(
            "cli-instance-renamed",
            "Renamed instance '{old}' to '{new}'",
            old = output.old_name,
            new = output.name
        ));
        Ok(())
    })
}

#[derive(Serialize)]
struct DeleteOutput {
    deleted_id: String,
    deleted_name: String,
    active_id: Option<String>,
}

pub fn run_delete(ctx: &CliContext, args: &DeleteArgs) -> anyhow::Result<()> {
    let mut mgr =
        InstanceManager::load(ctx.dirs.versions_dir(), ctx.dirs.config_dir().to_path_buf())
            .localize()?;
    let instance = resolve_instance(&mgr, args.instance.as_deref(), ctx)?;

    if !args.yes {
        if !ctx.interactive {
            bail!(t!(
                "cli-instance-error-delete-confirm",
                "Pass --yes to delete an instance in non-interactive mode"
            ));
        }

        ctx.mark_prompt_open();
        let confirmed = cliclack::confirm(t!(
            "cli-instance-confirm-delete",
            "Delete instance '{name}' ({id}) and all its files?",
            name = instance.config.name,
            id = instance.id()
        ))
        .initial_value(false)
        .interact()?;

        if !confirmed {
            bail!(t!("cli-instance-delete-cancelled", "Deletion cancelled"));
        }
    }

    let deleted_id = instance.id().to_owned();
    let deleted_name = instance.config.name.clone();

    mgr.remove_instance(&deleted_id).localize()?;
    mgr.save().localize()?;

    let output = DeleteOutput {
        deleted_id,
        deleted_name,
        active_id: mgr.config.active_id.clone(),
    };

    ctx.output(&output, || {
        let msg = t!(
            "cli-instance-deleted",
            "Deleted instance '{name}' ({id})",
            name = output.deleted_name,
            id = output.deleted_id
        );
        if ctx.has_intro() {
            ctx.finish_outro(msg)?;
        } else {
            ctx.print_ok(&msg);
        }
        Ok(())
    })
}

#[derive(Serialize)]
struct ModStats {
    total: usize,
    enabled: usize,
    disabled: usize,
}

#[derive(Serialize)]
struct InstanceStats {
    mods: ModStats,
    saves_count: usize,
    pending_manual_downloads: usize,
}

#[derive(Serialize)]
struct InfoOutput {
    active: bool,
    dir: PathBuf,
    #[serde(flatten)]
    stats: InstanceStats,
    #[serde(flatten)]
    config: InstanceConfig,
}

fn collect_instance_stats(instance: &Instance) -> InstanceStats {
    let mod_entries = mods::list_mods(&instance.mods_dir()).unwrap_or_default();
    let total = mod_entries.len();
    let enabled = mod_entries.iter().filter(|m| m.enabled).count();
    let mod_stats = ModStats {
        total,
        enabled,
        disabled: total - enabled,
    };

    let saves_count = std::fs::read_dir(instance.saves_dir())
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| entry.path().is_dir())
                .count()
        })
        .unwrap_or(0);

    let pending_manual_downloads = if manual::exists(instance.game_dir()) {
        manual::load(instance.game_dir())
            .and_then(|files| manual::find_missing(instance.game_dir(), &files))
            .map(|missing| missing.len())
            .unwrap_or(0)
    } else {
        0
    };

    InstanceStats {
        mods: mod_stats,
        saves_count,
        pending_manual_downloads,
    }
}

fn print_instance_info(ctx: &CliContext, output: &InfoOutput) -> anyhow::Result<()> {
    let cfg = &output.config;
    let global = &ctx.config;

    let mut title = format!(
        "{}",
        cfg.name
            .if_supports_color(Stream::Stderr, |t| t.style(Style::new().cyan().bold()))
    );
    if output.active {
        let badge = format!("({})", t!("cli-instance-badge-active", "active"));
        title.push(' ');
        title.push_str(
            &badge
                .if_supports_color(Stream::Stderr, |t| t.style(Style::new().green().bold()))
                .to_string(),
        );
    }
    if cfg.is_modpack {
        let badge = format!("({})", t!("cli-instance-badge-modpack", "modpack"));
        title.push(' ');
        title.push_str(
            &badge
                .if_supports_color(Stream::Stderr, |t| t.magenta())
                .to_string(),
        );
    }
    ctx.write_stderr(&title);

    // Overview
    ctx.print_kv(&t!("cli-instance-label-id", "ID"), &cfg.id, None);
    let version_type = cfg.version_type.map(|vt| match vt {
        VersionType::Release => t!("version-type-release", "Release"),
        VersionType::Snapshot => t!("version-type-snapshot", "Snapshot"),
        VersionType::OldBeta => t!("version-type-old-beta", "Beta"),
        VersionType::OldAlpha => t!("version-type-old-alpha", "Alpha"),
    });
    ctx.print_kv(
        &t!("cli-instance-label-version", "Version"),
        &cfg.game_version,
        version_type.as_deref(),
    );
    ctx.print_kv(
        &t!("cli-instance-label-loader", "Loader"),
        cfg.mod_loader.label(),
        cfg.mod_loader_version.as_deref(),
    );
    ctx.print_kv(
        &t!("cli-instance-label-dir", "Directory"),
        &output.dir.display().to_string(),
        None,
    );

    if cfg.mod_loader != ModLoader::Vanilla || output.stats.mods.total > 0 {
        let detail = t!(
            "cli-instance-mods-detail",
            "{enabled} enabled, {disabled} disabled",
            enabled = output.stats.mods.enabled,
            disabled = output.stats.mods.disabled
        );
        ctx.print_kv(
            &t!("cli-instance-label-mods", "Mods"),
            &output.stats.mods.total.to_string(),
            Some(&detail),
        );
    }

    ctx.print_kv(
        &t!("cli-instance-label-saves", "Saves"),
        &output.stats.saves_count.to_string(),
        None,
    );
    if output.stats.pending_manual_downloads > 0 {
        ctx.print_warn(&t!(
            "cli-instance-warning-manual-downloads",
            "{count} manual download(s) missing",
            count = output.stats.pending_manual_downloads
        ));
    }

    // Settings section
    ctx.write_stderr("");
    ctx.write_stderr(
        &t!("cli-instance-section-settings", "Settings")
            .if_supports_color(Stream::Stderr, |t| t.style(Style::new().green().bold()))
            .to_string(),
    );

    let custom = cfg.custom_settings;
    let source_tag = |overridden: bool| {
        if overridden {
            t!("cli-instance-source-custom", "custom")
        } else {
            t!("cli-instance-source-global", "global")
        }
    };

    ctx.print_kv(
        &t!("cli-instance-label-settings-mode", "Mode"),
        &if custom {
            t!("cli-instance-mode-custom", "Custom")
        } else {
            t!("cli-instance-mode-global", "Global")
        },
        None,
    );

    let java_overridden = custom && cfg.java.is_some();
    let eff_java = if java_overridden {
        cfg.java.as_ref()
    } else {
        global.default_java.as_ref()
    };
    let java_val = eff_java.map_or_else(
        || t!("cli-instance-value-auto", "Auto"),
        |p| p.display().to_string(),
    );
    ctx.print_kv(
        &t!("cli-instance-label-java", "Java"),
        &java_val,
        Some(&source_tag(java_overridden)),
    );

    let auto_mem_overridden = custom && cfg.auto_memory.is_some();
    let eff_auto_mem = if auto_mem_overridden {
        cfg.auto_memory.unwrap_or(global.auto_memory)
    } else {
        global.auto_memory
    };
    let (mem_val, mem_src) = if eff_auto_mem {
        (
            t!("cli-instance-value-auto", "Auto"),
            source_tag(auto_mem_overridden),
        )
    } else {
        let max_overridden = custom && cfg.max_memory_mb.is_some();
        let max_mb = if max_overridden {
            cfg.max_memory_mb.unwrap_or(global.max_memory_mb)
        } else {
            global.max_memory_mb
        };
        (format!("{max_mb} MB"), source_tag(max_overridden))
    };
    ctx.print_kv(
        &t!("cli-instance-label-memory", "Memory"),
        &mem_val,
        Some(&mem_src),
    );

    let resolve_bool = |opt: Option<bool>, fallback: bool| {
        if custom {
            opt.unwrap_or(fallback)
        } else {
            fallback
        }
    };
    let mut flags = Vec::new();
    if resolve_bool(cfg.force_wayland, global.force_wayland) {
        flags.push(t!("cli-instance-flag-wayland", "Wayland"));
    }
    if resolve_bool(cfg.use_discrete_gpu, global.use_discrete_gpu) {
        flags.push(t!("cli-instance-flag-dgpu", "Discrete GPU"));
    }
    if resolve_bool(cfg.fullscreen, global.fullscreen) {
        flags.push(t!("cli-instance-flag-fullscreen", "Fullscreen"));
    }
    if cfg.skip_integrity_check {
        flags.push(t!("cli-instance-flag-skip-integrity", "Skip integrity"));
    }
    if cfg.skip_java_compatibility_check {
        flags.push(t!("cli-instance-flag-skip-java", "Skip Java check"));
    }

    if !flags.is_empty() {
        ctx.print_kv(
            &t!("cli-instance-label-options", "Options"),
            &flags.join(", "),
            None,
        );
    }

    if !cfg.extra_jvm_args.is_empty() {
        ctx.print_kv(
            &t!("cli-instance-label-jvm-args", "JVM Args"),
            &cfg.extra_jvm_args.join(" "),
            None,
        );
    }

    let eff_wrapper = if custom {
        cfg.wrapper_command
            .as_deref()
            .unwrap_or(&global.wrapper_command)
    } else {
        &global.wrapper_command
    };
    if !eff_wrapper.is_empty() {
        ctx.print_kv(
            &t!("cli-instance-label-wrapper", "Wrapper"),
            &eff_wrapper.join(" "),
            None,
        );
    }

    Ok(())
}

pub fn run_info(ctx: &CliContext, args: &InfoArgs) -> anyhow::Result<()> {
    let mgr = InstanceManager::load(ctx.dirs.versions_dir(), ctx.dirs.config_dir().to_path_buf())
        .localize()?;
    let instance = resolve_instance(&mgr, args.instance.as_deref(), ctx)?;
    let active = mgr.config.active_id.as_deref() == Some(instance.id());

    let stats = collect_instance_stats(&instance);

    let output = InfoOutput {
        active,
        dir: instance.dir.clone(),
        stats,
        config: instance.config.clone(),
    };

    ctx.output(&output, || print_instance_info(ctx, &output))
}

#[derive(Serialize)]
struct InstanceSummary {
    id: String,
    name: String,
    active: bool,
    game_version: String,
    mod_loader: ModLoader,
    mod_loader_version: Option<String>,
    is_modpack: bool,
    created_at: u64,
    last_play_at: u64,
    dir: PathBuf,
}

pub fn run_list(ctx: &CliContext, args: &ListArgs) -> anyhow::Result<()> {
    let mut mgr =
        InstanceManager::load(ctx.dirs.versions_dir(), ctx.dirs.config_dir().to_path_buf())
            .localize()?;
    // Only modifies memory here; does not save the configuration
    if let Some(sort) = args.sort {
        mgr.config.sort_by = sort.into();
    }
    if let Some(order) = args.order {
        mgr.config.sort_order = order.into();
    }

    let active_id = mgr.config.active_id.as_deref();
    let items: Vec<InstanceSummary> = mgr
        .sorted_instances()
        .into_iter()
        .map(|inst| InstanceSummary {
            id: inst.id().to_owned(),
            name: inst.config.name.clone(),
            active: active_id == Some(inst.id()),
            game_version: inst.config.game_version.clone(),
            mod_loader: inst.config.mod_loader,
            mod_loader_version: inst.config.mod_loader_version.clone(),
            is_modpack: inst.config.is_modpack,
            created_at: inst.config.created_at,
            last_play_at: inst.config.last_play_at,
            dir: inst.dir.clone(),
        })
        .collect();

    ctx.output(&items, || {
        if args.quiet {
            for item in &items {
                ctx.write_stdout(&item.id)?;
            }
            return Ok(());
        }

        if items.is_empty() {
            ctx.print_warn(&t!("cli-instance-list-empty", "No instances found"));
            return Ok(());
        }

        let use_color = console::colors_enabled();
        let mut table = Table::new();
        table
            .load_style(presets::UTF8_FULL_CONDENSED)
            .set_content_arrangement(ContentArrangement::Dynamic);
        if use_color {
            table.enforce_styling();
        }

        let header = |text: &str| {
            let cell = Cell::new(text);
            if use_color {
                cell.fg(Color::Cyan).add_attribute(Attribute::Bold)
            } else {
                cell
            }
        };

        table.set_header([
            Cell::new(""),
            header(&t!("cli-instance-col-name", "Name")),
            header(&t!("cli-instance-col-id", "ID")),
            header(&t!("cli-instance-col-version", "Version")),
            header(&t!("cli-instance-col-loader", "Loader")),
        ]);

        for item in &items {
            let mut star = Cell::new(if item.active { "*" } else { "" });
            let mut id_cell = Cell::new(&item.id);
            let mut name_cell = Cell::new(&item.name);
            let mut loader_cell = Cell::new(item.mod_loader.label());

            if use_color {
                if item.active {
                    star = star.fg(Color::Green).add_attribute(Attribute::Bold);
                    id_cell = id_cell.add_attribute(Attribute::Bold);
                    name_cell = name_cell.add_attribute(Attribute::Bold);
                }
                let loader_color = match item.mod_loader {
                    ModLoader::Vanilla => Color::DarkGrey,
                    ModLoader::Fabric => Color::Green,
                    ModLoader::Forge => Color::Yellow,
                    ModLoader::NeoForge => Color::Red,
                    ModLoader::Quilt => Color::Magenta,
                };
                loader_cell = loader_cell.fg(loader_color);
            }

            table.add_row([
                star,
                name_cell,
                id_cell,
                Cell::new(&item.game_version),
                loader_cell,
            ]);
        }

        ctx.write_stdout(&table.to_string())
    })
}

pub async fn run(ctx: &CliContext, args: &InstanceArgs) -> anyhow::Result<()> {
    match &args.command {
        InstanceCommand::List(args) => run_list(ctx, args),
        InstanceCommand::Info(args) => run_info(ctx, args),
        InstanceCommand::Path(args) => run_path(ctx, args),
        InstanceCommand::Rename(args) => run_rename(ctx, args),
        InstanceCommand::Delete(args) => run_delete(ctx, args),
        InstanceCommand::Active(args) => run_active(ctx, args),
    }
}
