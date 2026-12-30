// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;

use anyhow::bail;
use craftport_core::{
    CoreError, Instance, InstanceConfig, InstanceManager, ModLoader, manual, mods,
};
use craftport_i18n::{LocalizedResultExt, t};
use craftport_minecraft::VersionType;
use serde::Serialize;
use tracing::warn;

use crate::{
    cli::instance::{
        ActiveArgs, DeleteArgs, InfoArgs, InstanceArgs, InstanceCommand, ListArgs, PathArgs,
        PathKind, RenameArgs,
    },
    commands::CliContext,
    ui::{self, format_section, new_table, table_header},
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

fn run_path(ctx: &CliContext, args: &PathArgs) -> anyhow::Result<()> {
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

fn run_active(ctx: &CliContext, args: &ActiveArgs) -> anyhow::Result<()> {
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
            let msg = t!(
                "cli-instance-active-set",
                "Active instance set to {name} ({id})",
                name = output.name,
                id = output.id
            );
            if ctx.has_intro() {
                ctx.finish_outro(msg)?;
            } else {
                ctx.print_ok(&msg);
            }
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

fn run_rename(ctx: &CliContext, args: &RenameArgs) -> anyhow::Result<()> {
    let mgr = InstanceManager::load(ctx.dirs.versions_dir(), ctx.dirs.config_dir().to_path_buf())
        .localize()?;

    let mut instance = resolve_instance(&mgr, args.instance.as_deref(), ctx)?;

    let raw_name = match &args.name {
        Some(name) => name.clone(),
        None => {
            if !ctx.interactive {
                bail!(t!(
                    "cli-instance-error-name-required",
                    "New instance name is required in non-interactive mode"
                ));
            }

            ctx.mark_prompt_open();
            cliclack::input(t!("cli-instance-prompt-new-name", "New instance name"))
                .default_input(&instance.config.name)
                .validate(|input: &String| InstanceConfig::validate_instance_name(input).localize())
                .interact()?
        }
    };

    InstanceConfig::validate_instance_name(&raw_name).localize()?;

    let old_name = instance.config.name.clone();
    let new_name = raw_name.trim().to_owned();
    instance.config.name = new_name.clone();
    instance.save_config().localize()?;

    let output = RenameOutput {
        id: instance.id().to_owned(),
        old_name,
        name: new_name,
    };

    ctx.output(&output, || {
        let msg = t!(
            "cli-instance-renamed",
            "Renamed instance '{old}' to '{new}'",
            old = output.old_name,
            new = output.name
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
struct DeleteOutput {
    deleted_id: String,
    deleted_name: String,
    active_id: Option<String>,
}

fn run_delete(ctx: &CliContext, args: &DeleteArgs) -> anyhow::Result<()> {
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
    mods: Option<ModStats>,
    saves_count: Option<usize>,
    pending_manual_downloads: Option<usize>,
}

#[derive(Serialize)]
struct InfoOutput {
    id: String,
    name: String,
    active: bool,
    dir: PathBuf,
    game_version: String,
    version_type: Option<VersionType>,
    mod_loader: ModLoader,
    mod_loader_version: Option<String>,
    is_modpack: bool,
    created_at: u64,
    last_play_at: u64,
    #[serde(flatten)]
    stats: InstanceStats,
    custom_settings: bool,
    java: Option<PathBuf>,
    min_memory_mb: Option<u32>,
    max_memory_mb: Option<u32>,
    auto_memory: Option<bool>,
    extra_jvm_args: Vec<String>,
    force_wayland: Option<bool>,
    use_discrete_gpu: Option<bool>,
    fullscreen: Option<bool>,
    auto_game_language: Option<bool>,
    skip_integrity_check: bool,
    skip_java_compatibility_check: bool,
    use_system_native_libs: Option<bool>,
    use_system_allocator: Option<bool>,
    disable_default_lwjgl: bool,
    custom_classpath: Option<String>,
    custom_lwjgl_library_path: Option<String>,
    wrapper_command: Option<Vec<String>>,
    env_var_keys: Vec<String>,
}

impl InfoOutput {
    fn from_instance(instance: &Instance, active: bool, stats: InstanceStats) -> Self {
        let cfg = &instance.config;
        Self {
            id: cfg.id.clone(),
            name: cfg.name.clone(),
            active,
            dir: instance.dir.clone(),
            game_version: cfg.game_version.clone(),
            version_type: cfg.version_type,
            mod_loader: cfg.mod_loader,
            mod_loader_version: cfg.mod_loader_version.clone(),
            is_modpack: cfg.is_modpack,
            created_at: cfg.created_at,
            last_play_at: cfg.last_play_at,
            stats,
            custom_settings: cfg.custom_settings,
            java: cfg.java.clone(),
            min_memory_mb: cfg.min_memory_mb,
            max_memory_mb: cfg.max_memory_mb,
            auto_memory: cfg.auto_memory,
            extra_jvm_args: cfg.extra_jvm_args.clone(),
            force_wayland: cfg.force_wayland,
            use_discrete_gpu: cfg.use_discrete_gpu,
            fullscreen: cfg.fullscreen,
            auto_game_language: cfg.auto_game_language,
            skip_integrity_check: cfg.skip_integrity_check,
            skip_java_compatibility_check: cfg.skip_java_compatibility_check,
            use_system_native_libs: cfg.use_system_native_libs,
            use_system_allocator: cfg.use_system_allocator,
            disable_default_lwjgl: cfg.disable_default_lwjgl,
            custom_classpath: cfg.custom_classpath.clone(),
            custom_lwjgl_library_path: cfg.custom_lwjgl_library_path.clone(),
            wrapper_command: cfg.wrapper_command.clone(),
            env_var_keys: cfg.env_vars.keys().cloned().collect(),
        }
    }
}

fn collect_instance_stats(instance: &Instance) -> InstanceStats {
    let mods = match mods::list_mods(&instance.mods_dir()) {
        Ok(entries) => {
            let total = entries.len();
            let enabled = entries.iter().filter(|m| m.enabled).count();
            Some(ModStats {
                total,
                enabled,
                disabled: total - enabled,
            })
        }
        Err(err) => {
            warn!(
                "Failed to list mods for instance '{}': {err}",
                instance.id()
            );
            None
        }
    };

    let saves_count = match std::fs::read_dir(instance.saves_dir()) {
        Ok(entries) => Some(
            entries
                .flatten()
                .filter(|entry| entry.path().is_dir())
                .count(),
        ),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Some(0),
        Err(err) => {
            warn!(
                "Failed to read saves for instance '{}': {err}",
                instance.id()
            );
            None
        }
    };

    let pending_manual_downloads = if manual::exists(instance.game_dir()) {
        match manual::load(instance.game_dir())
            .and_then(|files| manual::find_missing(instance.game_dir(), &files))
        {
            Ok(missing) => Some(missing.len()),
            Err(err) => {
                warn!(
                    "Failed to inspect manual downloads for instance '{}': {err}",
                    instance.id()
                );
                None
            }
        }
    } else {
        Some(0)
    };

    InstanceStats {
        mods,
        saves_count,
        pending_manual_downloads,
    }
}

fn print_instance_info(
    ctx: &CliContext,
    instance: &Instance,
    active: bool,
    stats: &InstanceStats,
) -> anyhow::Result<()> {
    let cfg = &instance.config;
    let global = &ctx.config;

    let mut title = ui::format_title(&cfg.name);

    if active {
        title.push(' ');
        title.push_str(&ui::format_active_badge(&t!(
            "cli-instance-badge-active",
            "active"
        )));
    }
    if cfg.is_modpack {
        title.push(' ');
        title.push_str(&ui::format_tag_badge(&t!(
            "cli-instance-badge-modpack",
            "modpack"
        )));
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
        &instance.dir.display().to_string(),
        None,
    );

    if let Some(mods) = &stats.mods
        && (cfg.mod_loader != ModLoader::Vanilla || mods.total > 0)
    {
        let detail = t!(
            "cli-instance-mods-detail",
            "{enabled} enabled, {disabled} disabled",
            enabled = mods.enabled,
            disabled = mods.disabled
        );
        ctx.print_kv(
            &t!("cli-instance-label-mods", "Mods"),
            &mods.total.to_string(),
            Some(&detail),
        );
    }

    if let Some(saves) = stats.saves_count {
        ctx.print_kv(
            &t!("cli-instance-label-saves", "Saves"),
            &saves.to_string(),
            None,
        );
    }

    if let Some(pending_manual_downloads) = stats.pending_manual_downloads
        && pending_manual_downloads > 0
    {
        ctx.print_warn(&t!(
            "cli-instance-warning-manual-downloads",
            "{count} manual download(s) missing",
            count = pending_manual_downloads
        ));
    }

    // Settings section
    ctx.write_stderr("");
    ctx.write_stderr(&format_section(&t!(
        "cli-instance-section-settings",
        "Settings"
    )));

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

    let eff_java = if custom {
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
        Some(&source_tag(custom)),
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

fn run_info(ctx: &CliContext, args: &InfoArgs) -> anyhow::Result<()> {
    let mgr = InstanceManager::load(ctx.dirs.versions_dir(), ctx.dirs.config_dir().to_path_buf())
        .localize()?;
    let instance = resolve_instance(&mgr, args.instance.as_deref(), ctx)?;
    let active = mgr.config.active_id.as_deref() == Some(instance.id());

    let stats = collect_instance_stats(&instance);

    let output = InfoOutput::from_instance(&instance, active, stats);

    ctx.output(&output, || {
        print_instance_info(ctx, &instance, active, &output.stats)
    })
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

fn run_list(ctx: &CliContext, args: &ListArgs) -> anyhow::Result<()> {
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

        let mut table = new_table();

        table.set_header([
            ui::table_cell("", false),
            table_header(&t!("cli-instance-col-name", "Name")),
            table_header(&t!("cli-instance-col-id", "ID")),
            table_header(&t!("cli-instance-col-version", "Version")),
            table_header(&t!("cli-instance-col-loader", "Loader")),
        ]);

        for item in &items {
            table.add_row([
                ui::table_active_marker(item.active),
                ui::table_cell(&item.name, item.active),
                ui::table_cell(&item.id, item.active),
                ui::table_cell(&item.game_version, false),
                ui::table_loader_cell(item.mod_loader),
            ]);
        }

        ctx.write_stderr(&table.to_string());
        Ok(())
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

pub async fn run_interactive(ctx: &CliContext) -> anyhow::Result<()> {
    if !ctx.interactive {
        bail!(t!(
            "cli-interactive-error-tty-required",
            "Interactive mode requires an interactive terminal"
        ));
    }

    ctx.mark_prompt_open();
    let action = cliclack::select(t!(
        "cli-instance-prompt-action",
        "Select an instance action"
    ))
    .item("list", t!("cli-instance-action-list", "List instances"), "")
    .item(
        "info",
        t!("cli-instance-action-info", "Show instance info"),
        "",
    )
    .item(
        "active",
        t!("cli-instance-action-active", "Switch active instance"),
        "",
    )
    .item(
        "rename",
        t!("cli-instance-action-rename", "Rename an instance"),
        "",
    )
    .item(
        "path",
        t!("cli-instance-action-path", "Show instance path"),
        "",
    )
    .item(
        "delete",
        t!("cli-instance-action-delete", "Delete an instance"),
        "",
    )
    .interact()?;

    match action {
        "list" => run_list(ctx, &ListArgs::default()),
        "info" => run_info(ctx, &InfoArgs::default()),
        "rename" => run_rename(ctx, &RenameArgs::default()),
        "path" => run_path(ctx, &PathArgs::default()),
        "delete" => run_delete(ctx, &DeleteArgs::default()),
        "active" => {
            let mgr =
                InstanceManager::load(ctx.dirs.versions_dir(), ctx.dirs.config_dir().to_path_buf())
                    .localize()?;
            let inst = resolve_instance(&mgr, None, ctx)?;
            run_active(
                ctx,
                &ActiveArgs {
                    instance: Some(inst.id().to_owned()),
                },
            )
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::{
        ColorChoice,
        instance::{SortByChoice, SortOrderChoice},
    };
    use craftport_common::{
        Language,
        fs::TempDirGuard,
        test_util::{strip_bidi_isolates, write_bytes},
    };
    use craftport_core::{
        InstancesSortBy, LauncherConfig, SortOrder,
        test_util::{mock_dirs_in, save_test_instance},
    };
    use craftport_i18n::apply_language;
    use craftport_minecraft::{ManualDownloadReason, ManualModpackFile};

    fn ctx_in(temp: &TempDirGuard, config: LauncherConfig, json: bool) -> CliContext {
        CliContext::new(mock_dirs_in(temp.path()), config, true, json)
    }

    fn extract_test_stdout<'a>(raw: &'a str, test_name: &str) -> &'a str {
        let start_marker = format!("test {test_name} ... ");
        let after_start = raw
            .split_once(&start_marker)
            .map(|(_, rest)| rest)
            .unwrap_or_else(|| panic!("missing start marker '{start_marker}' in:\n{raw}"));
        let before_result = after_start
            .split_once("\ntest result:")
            .map(|(body, _)| body)
            .unwrap_or_else(|| panic!("missing test result marker in:\n{raw}"));
        before_result
            .strip_suffix("ok\n")
            .or_else(|| before_result.strip_suffix("ok\r\n"))
            .unwrap_or_else(|| panic!("missing trailing 'ok' in:\n{before_result}"))
    }

    #[test]
    fn test_run_path_all_kinds_ensure_and_json() {
        const ENV_VAR: &str = "CRAFTPORT_CLI_INSTANCE_PATH_TEST_MODE";
        const TEST_NAME: &str =
            "commands::instance::tests::test_run_path_all_kinds_ensure_and_json";

        match std::env::var(ENV_VAR).ok().as_deref() {
            Some("json_mods") => {
                let temp = TempDirGuard::create_in_temp("cli_inst_path_json")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), true);
                let inst = save_test_instance("alpha", "Alpha", "1.21.4", &ctx.dirs.versions_dir());
                assert!(!inst.mods_dir().exists());

                run_path(
                    &ctx,
                    &PathArgs {
                        instance: Some("alpha".to_string()),
                        kind: PathKind::Mods,
                        ensure: true,
                    },
                )
                .expect("run_path --ensure should succeed");
                assert!(inst.mods_dir().is_dir());
                return;
            }
            Some("human_config") => {
                let temp = TempDirGuard::create_in_temp("cli_inst_path_human")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), false);
                let inst = save_test_instance("alpha", "Alpha", "1.21.4", &ctx.dirs.versions_dir());

                run_path(
                    &ctx,
                    &PathArgs {
                        instance: Some("alpha".to_string()),
                        kind: PathKind::Config,
                        ensure: true,
                    },
                )
                .expect("run_path config --ensure should succeed");
                assert!(
                    inst.config_file().is_file(),
                    "--ensure on PathKind::Config must keep craftport.toml as a file"
                );
                return;
            }
            Some("all_kinds") => {
                let temp = TempDirGuard::create_in_temp("cli_inst_path_kinds")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), true);
                let inst = save_test_instance("alpha", "Alpha", "1.21.4", &ctx.dirs.versions_dir());

                let dir_kinds = [
                    (PathKind::Root, inst.game_dir().to_path_buf()),
                    (PathKind::Saves, inst.saves_dir()),
                    (PathKind::Mods, inst.mods_dir()),
                    (PathKind::Resourcepacks, inst.resourcepacks_dir()),
                    (PathKind::Shaderpacks, inst.shaderpacks_dir()),
                    (PathKind::Schematics, inst.schematics_dir()),
                    (PathKind::Screenshots, inst.screenshots_dir()),
                    (PathKind::Logs, inst.logs_dir()),
                    (PathKind::Natives, inst.natives_dir()),
                ];

                for (kind, expected_dir) in dir_kinds {
                    run_path(
                        &ctx,
                        &PathArgs {
                            instance: Some("alpha".to_string()),
                            kind,
                            ensure: false,
                        },
                    )
                    .unwrap_or_else(|err| panic!("run_path({kind:?}, ensure=false) failed: {err}"));
                    if kind != PathKind::Root {
                        assert!(
                            !expected_dir.exists(),
                            "{kind:?} should not be created when ensure=false"
                        );
                    }

                    run_path(
                        &ctx,
                        &PathArgs {
                            instance: Some("alpha".to_string()),
                            kind,
                            ensure: true,
                        },
                    )
                    .unwrap_or_else(|err| panic!("run_path({kind:?}, ensure=true) failed: {err}"));
                    assert!(
                        expected_dir.is_dir(),
                        "{kind:?} directory should exist after ensure=true"
                    );
                }
                return;
            }
            Some(other) => panic!("unexpected {ENV_VAR} value: {other}"),
            None => {}
        }

        // Verify every PathKind with and without --ensure inside a subprocess to keep stdout clean.
        craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "all_kinds")],
            &[],
        );

        let json_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "json_mods")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let json_stdout = String::from_utf8_lossy(&json_out.stdout);
        let body = extract_test_stdout(&json_stdout, TEST_NAME);
        let parsed: serde_json::Value = serde_json::from_str(body.trim())
            .unwrap_or_else(|err| panic!("expected JSON on stdout: {err}\n{body}"));
        assert_eq!(parsed["id"], "alpha");
        assert_eq!(parsed["kind"], "mods");
        assert!(
            parsed["path"]
                .as_str()
                .is_some_and(|p| p.ends_with("/alpha/mods") || p.ends_with("\\alpha\\mods")),
            "unexpected path JSON: {parsed}"
        );
        assert!(String::from_utf8_lossy(&json_out.stderr).trim().is_empty());

        let human_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "human_config")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let human_stdout = String::from_utf8_lossy(&human_out.stdout);
        let path_line = extract_test_stdout(&human_stdout, TEST_NAME).trim();
        assert!(
            path_line.ends_with("craftport.toml"),
            "expected config file path on stdout, got: {path_line:?}"
        );
        assert!(String::from_utf8_lossy(&human_out.stderr).trim().is_empty());
    }

    #[test]
    fn test_run_active_get_set_and_json() {
        const ENV_VAR: &str = "CRAFTPORT_CLI_INSTANCE_ACTIVE_TEST_MODE";
        const TEST_NAME: &str = "commands::instance::tests::test_run_active_get_set_and_json";

        match std::env::var(ENV_VAR).ok().as_deref() {
            Some("none_json") => {
                let temp = TempDirGuard::create_in_temp("cli_inst_active_none_json")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), true);
                run_active(&ctx, &ActiveArgs { instance: None })
                    .expect("run_active with no instances should succeed");
                return;
            }
            Some("none_human") => {
                apply_language(Language::English);
                ColorChoice::Never.apply();
                let temp = TempDirGuard::create_in_temp("cli_inst_active_none_human")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), false);
                run_active(&ctx, &ActiveArgs { instance: None })
                    .expect("run_active with no active instance should succeed");
                return;
            }
            Some("set_json") => {
                let temp = TempDirGuard::create_in_temp("cli_inst_active_set_json")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), true);
                save_test_instance("alpha", "Alpha Pack", "1.21.4", &ctx.dirs.versions_dir());
                save_test_instance("beta", "Beta Pack", "1.20.1", &ctx.dirs.versions_dir());

                run_active(
                    &ctx,
                    &ActiveArgs {
                        instance: Some("beta pack".to_string()),
                    },
                )
                .expect("setting active instance by name should succeed");

                let reloaded =
                    InstanceManager::load(ctx.dirs.versions_dir(), ctx.dirs.config_dir().into())
                        .expect("should reload manager");
                assert_eq!(reloaded.config.active_id.as_deref(), Some("beta"));
                return;
            }
            Some("get_json") => {
                let temp = TempDirGuard::create_in_temp("cli_inst_active_get_json")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), true);
                save_test_instance("alpha", "Alpha Pack", "1.21.4", &ctx.dirs.versions_dir());
                let mut mgr =
                    InstanceManager::load(ctx.dirs.versions_dir(), ctx.dirs.config_dir().into())
                        .expect("should load manager");
                mgr.set_active_instance("alpha")
                    .expect("should set active instance");
                mgr.save().expect("should save manager");

                run_active(&ctx, &ActiveArgs { instance: None })
                    .expect("querying active instance should succeed");
                return;
            }
            Some(other) => panic!("unexpected {ENV_VAR} value: {other}"),
            None => {}
        }

        let none_json_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "none_json")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let none_json_stdout = String::from_utf8_lossy(&none_json_out.stdout);
        let parsed_none: serde_json::Value =
            serde_json::from_str(extract_test_stdout(&none_json_stdout, TEST_NAME).trim())
                .expect("expected valid JSON null");
        assert!(parsed_none.is_null(), "expected null, got: {parsed_none}");

        let none_human_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "none_human")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let none_human_stderr = String::from_utf8_lossy(&none_human_out.stderr);
        assert!(
            none_human_stderr.contains("No active instance selected"),
            "expected warning on stderr, got:\n{none_human_stderr}"
        );
        let none_human_stdout = String::from_utf8_lossy(&none_human_out.stdout);
        assert!(
            extract_test_stdout(&none_human_stdout, TEST_NAME)
                .trim()
                .is_empty()
        );

        let set_json_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "set_json")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let set_stdout = String::from_utf8_lossy(&set_json_out.stdout);
        let parsed_set: serde_json::Value =
            serde_json::from_str(extract_test_stdout(&set_stdout, TEST_NAME).trim())
                .expect("expected valid JSON object");
        assert_eq!(parsed_set["id"], "beta");
        assert_eq!(parsed_set["name"], "Beta Pack");

        let get_json_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "get_json")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let get_stdout = String::from_utf8_lossy(&get_json_out.stdout);
        let parsed_get: serde_json::Value =
            serde_json::from_str(extract_test_stdout(&get_stdout, TEST_NAME).trim())
                .expect("expected valid JSON object");
        assert_eq!(parsed_get["id"], "alpha");
        assert_eq!(parsed_get["name"], "Alpha Pack");
    }

    #[test]
    fn test_run_rename_trims_validates_and_persists() {
        const ENV_VAR: &str = "CRAFTPORT_CLI_INSTANCE_RENAME_TEST_MODE";
        const TEST_NAME: &str =
            "commands::instance::tests::test_run_rename_trims_validates_and_persists";

        if std::env::var(ENV_VAR).ok().as_deref() == Some("json") {
            let temp = TempDirGuard::create_in_temp("cli_inst_rename_json")
                .expect("failed to create tempdir");
            let ctx = ctx_in(&temp, LauncherConfig::default(), true);
            save_test_instance("alpha", "Old Name", "1.21.4", &ctx.dirs.versions_dir());

            run_rename(
                &ctx,
                &RenameArgs {
                    instance: Some("alpha".to_string()),
                    name: Some("  Trimmed Name  ".to_string()),
                },
            )
            .expect("rename should succeed");

            let reloaded =
                InstanceManager::load(ctx.dirs.versions_dir(), ctx.dirs.config_dir().into())
                    .expect("should reload manager");
            assert_eq!(
                reloaded
                    .instance("alpha")
                    .expect("instance exists")
                    .config
                    .name,
                "Trimmed Name"
            );
            return;
        }

        // Invalid names must fail without modifying persisted config.
        let temp = TempDirGuard::create_in_temp("cli_inst_rename_invalid")
            .expect("failed to create tempdir");
        let ctx = ctx_in(&temp, LauncherConfig::default(), true);
        save_test_instance("alpha", "Original", "1.21.4", &ctx.dirs.versions_dir());

        for bad_name in ["   ", "Line\nBreak", "Tab\tChar"] {
            let err = run_rename(
                &ctx,
                &RenameArgs {
                    instance: Some("alpha".to_string()),
                    name: Some(bad_name.to_string()),
                },
            );
            assert!(err.is_err(), "rename with {bad_name:?} should fail");
        }

        let reloaded = InstanceManager::load(ctx.dirs.versions_dir(), ctx.dirs.config_dir().into())
            .expect("should reload manager");
        assert_eq!(
            reloaded
                .instance("alpha")
                .expect("instance exists")
                .config
                .name,
            "Original"
        );

        let out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "json")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let parsed: serde_json::Value =
            serde_json::from_str(extract_test_stdout(&stdout, TEST_NAME).trim())
                .expect("expected valid JSON");
        assert_eq!(parsed["id"], "alpha");
        assert_eq!(parsed["old_name"], "Old Name");
        assert_eq!(parsed["name"], "Trimmed Name");
    }

    #[test]
    fn test_run_rename_requires_args_in_non_interactive_mode() {
        let temp = TempDirGuard::create_in_temp("cli_inst_rename_non_interactive")
            .expect("failed to create tempdir");
        let ctx = ctx_in(&temp, LauncherConfig::default(), true);
        save_test_instance("alpha", "Original", "1.21.4", &ctx.dirs.versions_dir());

        let missing_instance = run_rename(&ctx, &RenameArgs::default())
            .expect_err("non-interactive rename without instance should fail");
        assert_eq!(
            missing_instance.to_string(),
            t!(
                "cli-launch-error-instance-required",
                "Instance ID or name is required in non-interactive mode"
            )
        );

        let missing_name = run_rename(
            &ctx,
            &RenameArgs {
                instance: Some("alpha".to_string()),
                name: None,
            },
        )
        .expect_err("non-interactive rename without new name should fail");
        assert_eq!(
            missing_name.to_string(),
            t!(
                "cli-instance-error-name-required",
                "New instance name is required in non-interactive mode"
            )
        );

        let reloaded = InstanceManager::load(ctx.dirs.versions_dir(), ctx.dirs.config_dir().into())
            .expect("should reload manager");
        assert_eq!(
            reloaded
                .instance("alpha")
                .expect("instance exists")
                .config
                .name,
            "Original"
        );
    }

    #[test]
    fn test_run_delete_requires_yes_and_updates_active() {
        const ENV_VAR: &str = "CRAFTPORT_CLI_INSTANCE_DELETE_TEST_MODE";
        const TEST_NAME: &str =
            "commands::instance::tests::test_run_delete_requires_yes_and_updates_active";

        if std::env::var(ENV_VAR).ok().as_deref() == Some("json") {
            let temp = TempDirGuard::create_in_temp("cli_inst_delete_json")
                .expect("failed to create tempdir");
            let ctx = ctx_in(&temp, LauncherConfig::default(), true);
            let alpha = save_test_instance("alpha", "Alpha", "1.21.4", &ctx.dirs.versions_dir());
            let beta = save_test_instance("beta", "Beta", "1.20.1", &ctx.dirs.versions_dir());

            let mut mgr =
                InstanceManager::load(ctx.dirs.versions_dir(), ctx.dirs.config_dir().into())
                    .expect("should load manager");
            mgr.set_active_instance("alpha")
                .expect("should set active instance");
            mgr.save().expect("should save manager");

            run_delete(
                &ctx,
                &DeleteArgs {
                    instance: Some("alpha".to_string()),
                    yes: true,
                },
            )
            .expect("delete with --yes should succeed");

            assert!(!alpha.game_dir().exists(), "deleted dir should be removed");
            assert!(beta.game_dir().is_dir(), "remaining instance should remain");

            let reloaded =
                InstanceManager::load(ctx.dirs.versions_dir(), ctx.dirs.config_dir().into())
                    .expect("should reload manager");
            assert!(reloaded.instance("alpha").is_none());
            assert_eq!(reloaded.config.active_id.as_deref(), Some("beta"));
            return;
        }

        // Non-interactive delete without --yes must fail and keep files intact.
        let temp = TempDirGuard::create_in_temp("cli_inst_delete_guard")
            .expect("failed to create tempdir");
        let ctx = ctx_in(&temp, LauncherConfig::default(), true);
        let alpha = save_test_instance("alpha", "Alpha", "1.21.4", &ctx.dirs.versions_dir());

        let err = run_delete(
            &ctx,
            &DeleteArgs {
                instance: Some("alpha".to_string()),
                yes: false,
            },
        );
        assert!(
            err.is_err(),
            "non-interactive delete without --yes must fail"
        );
        assert!(
            alpha.game_dir().is_dir(),
            "instance directory must not be deleted when confirmation is missing"
        );

        let out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "json")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let parsed: serde_json::Value =
            serde_json::from_str(extract_test_stdout(&stdout, TEST_NAME).trim())
                .expect("expected valid JSON");
        assert_eq!(parsed["deleted_id"], "alpha");
        assert_eq!(parsed["deleted_name"], "Alpha");
        assert_eq!(parsed["active_id"], "beta");
    }

    #[test]
    fn test_collect_instance_stats_mods_saves_and_manual_downloads() {
        let temp =
            TempDirGuard::create_in_temp("cli_inst_stats").expect("failed to create tempdir");
        let inst = save_test_instance("alpha", "Alpha", "1.21.4", temp.path());

        // Missing mods/, saves/, and manual_downloads.json should report Some(0), not None.
        let empty_stats = collect_instance_stats(&inst);
        let empty_mods = empty_stats
            .mods
            .expect("missing mods dir should report zero mods");
        assert_eq!(empty_mods.total, 0);
        assert_eq!(empty_mods.enabled, 0);
        assert_eq!(empty_mods.disabled, 0);
        assert_eq!(empty_stats.saves_count, Some(0));
        assert_eq!(empty_stats.pending_manual_downloads, Some(0));

        // 2 enabled mods + 1 disabled mod + 1 unrelated non-mod file.
        write_bytes(&inst.mods_dir().join("sodium.jar"), b"fake-jar-1");
        write_bytes(&inst.mods_dir().join("lithium.jar"), b"fake-jar-2");
        write_bytes(&inst.mods_dir().join("iris.jar.disabled"), b"fake-jar-3");
        write_bytes(&inst.mods_dir().join("notes.txt"), b"ignored");

        // 2 save directories + 1 regular file that should not be counted.
        std::fs::create_dir_all(inst.saves_dir().join("Survival")).expect("create save 1");
        std::fs::create_dir_all(inst.saves_dir().join("Creative")).expect("create save 2");
        write_bytes(&inst.saves_dir().join("readme.txt"), b"not a world");

        // 2 missing manual downloads persisted in manual_downloads.json.
        let manual_files = vec![
            ManualModpackFile {
                project_id: 100,
                file_id: 1001,
                project_name: Some("Restricted Mod A".to_string()),
                file_name: Some("mod-a.jar".to_string()),
                target_dir: "mods".to_string(),
                page_url: "https://example.com/a".to_string(),
                required: true,
                reason: ManualDownloadReason::DistributionDisabled,
                file_length: Some(999),
                sha1: Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_string()),
                md5: None,
            },
            ManualModpackFile {
                project_id: 200,
                file_id: 2002,
                project_name: Some("Restricted Pack B".to_string()),
                file_name: Some("pack-b.zip".to_string()),
                target_dir: "resourcepacks".to_string(),
                page_url: "https://example.com/b".to_string(),
                required: false,
                reason: ManualDownloadReason::MetadataNotFound,
                file_length: Some(888),
                sha1: None,
                md5: None,
            },
        ];
        manual::save(inst.game_dir(), &manual_files).expect("save manual downloads manifest");

        let stats = collect_instance_stats(&inst);
        let mods = stats.mods.expect("mods stats should be present");
        assert_eq!(mods.total, 3);
        assert_eq!(mods.enabled, 2);
        assert_eq!(mods.disabled, 1);
        assert_eq!(stats.saves_count, Some(2));
        assert_eq!(stats.pending_manual_downloads, Some(2));

        // Real read/parse errors must return None rather than silently reporting 0.
        let broken = save_test_instance("broken", "Broken", "1.21.4", temp.path());
        write_bytes(&broken.mods_dir(), b"not a directory");
        write_bytes(&broken.saves_dir(), b"not a directory");
        write_bytes(
            &broken.game_dir().join(manual::MANUAL_DOWNLOADS_FILE),
            b"{ invalid json",
        );

        let broken_stats = collect_instance_stats(&broken);
        assert!(
            broken_stats.mods.is_none(),
            "unreadable mods dir must return None"
        );
        assert!(
            broken_stats.saves_count.is_none(),
            "unreadable saves dir must return None"
        );
        assert!(
            broken_stats.pending_manual_downloads.is_none(),
            "corrupted manual downloads manifest must return None"
        );
    }

    #[test]
    fn test_run_info_json_and_human_effective_settings() {
        const ENV_VAR: &str = "CRAFTPORT_CLI_INSTANCE_INFO_TEST_MODE";
        const TEST_NAME: &str =
            "commands::instance::tests::test_run_info_json_and_human_effective_settings";

        match std::env::var(ENV_VAR).ok().as_deref() {
            Some("json") => {
                let temp = TempDirGuard::create_in_temp("cli_inst_info_json")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), true);
                let mut inst =
                    save_test_instance("alpha", "Alpha Pack", "1.21.4", &ctx.dirs.versions_dir());
                inst.config.mod_loader = ModLoader::Fabric;
                inst.config.mod_loader_version = Some("0.16.10".to_string());
                inst.config.is_modpack = true;
                inst.config
                    .env_vars
                    .insert("API_TOKEN".to_string(), "super-secret-value".to_string());
                inst.config.env_vars.insert(
                    "HTTP_PROXY".to_string(),
                    "http://user:pass@proxy.local:8080".to_string(),
                );
                inst.save_config().expect("save updated config");
                write_bytes(&inst.mods_dir().join("a.jar"), b"mod");
                std::fs::create_dir_all(inst.saves_dir().join("World")).expect("create save");

                let mut mgr =
                    InstanceManager::load(ctx.dirs.versions_dir(), ctx.dirs.config_dir().into())
                        .expect("load manager");
                mgr.set_active_instance("alpha").expect("set active");
                mgr.save().expect("save manager");

                run_info(
                    &ctx,
                    &InfoArgs {
                        instance: Some("alpha".to_string()),
                    },
                )
                .expect("run_info JSON should succeed");
                return;
            }
            Some("json_stat_errors") => {
                let temp = TempDirGuard::create_in_temp("cli_inst_info_json_stat_errors")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), true);
                let inst =
                    save_test_instance("broken", "Broken Pack", "1.21.4", &ctx.dirs.versions_dir());
                write_bytes(&inst.mods_dir(), b"not a dir");
                write_bytes(&inst.saves_dir(), b"not a dir");
                write_bytes(
                    &inst.game_dir().join(manual::MANUAL_DOWNLOADS_FILE),
                    b"not valid json",
                );

                run_info(
                    &ctx,
                    &InfoArgs {
                        instance: Some("broken".to_string()),
                    },
                )
                .expect("run_info JSON should succeed even when stats fail to read");
                return;
            }
            Some("custom_auto_java") => {
                apply_language(Language::English);
                ColorChoice::Never.apply();
                let temp = TempDirGuard::create_in_temp("cli_inst_info_custom_auto_java")
                    .expect("failed to create tempdir");
                let global = LauncherConfig {
                    default_java: Some(PathBuf::from("/usr/lib/jvm/global-java-21/bin/java")),
                    auto_memory: true,
                    ..Default::default()
                };
                let ctx = ctx_in(&temp, global, false);
                let mut inst =
                    save_test_instance("alpha", "Custom Auto", "1.21.4", &ctx.dirs.versions_dir());
                // Regression: custom_settings = true with java = None means Auto (custom),
                // NOT falling back to global.default_java.
                inst.config.custom_settings = true;
                inst.config.java = None;
                inst.save_config().expect("save config");

                run_info(
                    &ctx,
                    &InfoArgs {
                        instance: Some("alpha".to_string()),
                    },
                )
                .expect("run_info human should succeed");
                return;
            }
            Some("custom_overrides") => {
                apply_language(Language::English);
                ColorChoice::Never.apply();
                let temp = TempDirGuard::create_in_temp("cli_inst_info_custom_overrides")
                    .expect("failed to create tempdir");
                let global = LauncherConfig {
                    default_java: Some(PathBuf::from("/usr/lib/jvm/global-java/bin/java")),
                    auto_memory: true,
                    max_memory_mb: 4096,
                    force_wayland: false,
                    use_discrete_gpu: false,
                    fullscreen: false,
                    ..Default::default()
                };
                let ctx = ctx_in(&temp, global, false);
                let mut inst =
                    save_test_instance("beta", "Modded Pack", "1.21.4", &ctx.dirs.versions_dir());
                inst.config.version_type = Some(VersionType::Release);
                inst.config.mod_loader = ModLoader::Fabric;
                inst.config.mod_loader_version = Some("0.16.10".to_string());
                inst.config.is_modpack = true;
                inst.config.custom_settings = true;
                inst.config.java = Some(PathBuf::from("/opt/java21/bin/java"));
                inst.config.auto_memory = Some(false);
                inst.config.max_memory_mb = Some(8192);
                inst.config.force_wayland = Some(true);
                inst.config.use_discrete_gpu = Some(true);
                inst.config.fullscreen = Some(true);
                inst.config.skip_integrity_check = true;
                inst.config.skip_java_compatibility_check = true;
                inst.config.extra_jvm_args = vec!["-XX:+UseZGC".to_string()];
                inst.config.wrapper_command = vec!["gamemoderun".to_string()].into();
                inst.save_config().expect("save config");

                let mut mgr =
                    InstanceManager::load(ctx.dirs.versions_dir(), ctx.dirs.config_dir().into())
                        .expect("load manager");
                mgr.set_active_instance("beta").expect("set active");
                mgr.save().expect("save manager");

                manual::save(
                    inst.game_dir(),
                    &[ManualModpackFile {
                        project_id: 1,
                        file_id: 2,
                        project_name: None,
                        file_name: Some("missing.jar".to_string()),
                        target_dir: "mods".to_string(),
                        page_url: "https://example.com".to_string(),
                        required: true,
                        reason: ManualDownloadReason::DistributionDisabled,
                        file_length: Some(10),
                        sha1: None,
                        md5: None,
                    }],
                )
                .expect("save manual download");

                run_info(
                    &ctx,
                    &InfoArgs {
                        instance: Some("beta".to_string()),
                    },
                )
                .expect("run_info human overrides should succeed");
                return;
            }
            Some(other) => panic!("unexpected {ENV_VAR} value: {other}"),
            None => {}
        }

        // 1. JSON mode output structure.
        let json_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "json")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let json_stdout = String::from_utf8_lossy(&json_out.stdout);
        let parsed: serde_json::Value =
            serde_json::from_str(extract_test_stdout(&json_stdout, TEST_NAME).trim())
                .expect("expected valid info JSON");
        assert_eq!(parsed["id"], "alpha");
        assert_eq!(parsed["name"], "Alpha Pack");
        assert_eq!(parsed["active"], true);
        assert_eq!(parsed["is_modpack"], true);
        assert_eq!(parsed["mod_loader"], "fabric");
        assert_eq!(parsed["mod_loader_version"], "0.16.10");
        assert_eq!(parsed["mods"]["total"], 1);
        assert_eq!(parsed["mods"]["enabled"], 1);
        assert_eq!(parsed["mods"]["disabled"], 0);
        assert_eq!(parsed["saves_count"], 1);
        assert_eq!(parsed["pending_manual_downloads"], 0);
        assert!(parsed["dir"].as_str().is_some());
        assert_eq!(
            parsed["env_var_keys"],
            serde_json::json!(["API_TOKEN", "HTTP_PROXY"])
        );
        assert!(
            parsed.get("env_vars").is_none(),
            "env_vars map must not be exposed in JSON output: {parsed}"
        );
        assert!(
            !json_stdout.contains("super-secret-value") && !json_stdout.contains("user:pass"),
            "env_vars values must never leak to JSON stdout:\n{json_stdout}"
        );

        // 1b. JSON mode serializes unreadable stats as null without failing the command.
        let stat_err_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "json_stat_errors")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let stat_err_stdout = String::from_utf8_lossy(&stat_err_out.stdout);
        let parsed_err: serde_json::Value =
            serde_json::from_str(extract_test_stdout(&stat_err_stdout, TEST_NAME).trim())
                .expect("expected valid JSON when stats fail");
        assert_eq!(parsed_err["id"], "broken");
        assert!(parsed_err["mods"].is_null());
        assert!(parsed_err["saves_count"].is_null());
        assert!(parsed_err["pending_manual_downloads"].is_null());

        // 2. Regression check: custom_settings = true && java = None -> Auto (custom).
        let auto_java_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "custom_auto_java")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let auto_java_stderr = String::from_utf8_lossy(&auto_java_out.stderr);
        assert!(
            auto_java_stderr.contains("Java: Auto (custom)"),
            "expected 'Java: Auto (custom)' on stderr, got:\n{auto_java_stderr}"
        );
        assert!(
            !auto_java_stderr.contains("global-java-21"),
            "custom_settings=true with java=None must not display global.default_java:\n{auto_java_stderr}"
        );

        // 3. Full custom overrides, badges, flags, and warnings on stderr.
        let overrides_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "custom_overrides")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let overrides_stderr = strip_bidi_isolates(&String::from_utf8_lossy(&overrides_out.stderr));
        let overrides_stdout = String::from_utf8_lossy(&overrides_out.stdout);
        assert!(
            extract_test_stdout(&overrides_stdout, TEST_NAME)
                .trim()
                .is_empty(),
            "human info output should stay off stdout"
        );
        for expected in [
            "Modded Pack (active) (modpack)",
            "Mode: Custom",
            "Java: /opt/java21/bin/java (custom)",
            "Memory: 8192 MB (custom)",
            "Wayland, Discrete GPU, Fullscreen, Skip integrity, Skip Java check",
            "JVM Args: -XX:+UseZGC",
            "Wrapper: gamemoderun",
            "1 manual download(s) missing",
        ] {
            assert!(
                overrides_stderr.contains(expected),
                "expected {expected:?} in stderr:\n{overrides_stderr}"
            );
        }
    }

    #[test]
    fn test_run_list_sorting_quiet_empty_and_output_streams() {
        const ENV_VAR: &str = "CRAFTPORT_CLI_INSTANCE_LIST_TEST_MODE";
        const TEST_NAME: &str =
            "commands::instance::tests::test_run_list_sorting_quiet_empty_and_output_streams";

        match std::env::var(ENV_VAR).ok().as_deref() {
            Some("empty") => {
                apply_language(Language::English);
                ColorChoice::Never.apply();
                let temp = TempDirGuard::create_in_temp("cli_inst_list_empty")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), false);
                run_list(&ctx, &ListArgs::default()).expect("empty list should succeed");
                return;
            }
            Some("quiet_sorted") => {
                let temp = TempDirGuard::create_in_temp("cli_inst_list_quiet")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), false);
                save_test_instance("inst-b", "Bravo", "1.21.4", &ctx.dirs.versions_dir());
                save_test_instance("inst-a", "Alpha", "1.20.1", &ctx.dirs.versions_dir());

                // Persist an initial sort preference to confirm --sort/--order does not overwrite it.
                let mut mgr =
                    InstanceManager::load(ctx.dirs.versions_dir(), ctx.dirs.config_dir().into())
                        .expect("load manager");
                mgr.config.sort_by = InstancesSortBy::LastPlayed;
                mgr.config.sort_order = SortOrder::Descending;
                mgr.save().expect("save manager");

                run_list(
                    &ctx,
                    &ListArgs {
                        sort: Some(SortByChoice::Name),
                        order: Some(SortOrderChoice::Ascending),
                        quiet: true,
                    },
                )
                .expect("quiet list should succeed");

                let reloaded =
                    InstanceManager::load(ctx.dirs.versions_dir(), ctx.dirs.config_dir().into())
                        .expect("reload manager");
                assert_eq!(reloaded.config.sort_by, InstancesSortBy::LastPlayed);
                assert_eq!(reloaded.config.sort_order, SortOrder::Descending);
                return;
            }
            Some("table_stderr") => {
                apply_language(Language::English);
                ColorChoice::Never.apply();
                let temp = TempDirGuard::create_in_temp("cli_inst_list_table")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), false);
                save_test_instance("alpha", "Alpha Pack", "1.21.4", &ctx.dirs.versions_dir());
                let mut mgr =
                    InstanceManager::load(ctx.dirs.versions_dir(), ctx.dirs.config_dir().into())
                        .expect("load manager");
                mgr.set_active_instance("alpha").expect("set active");
                mgr.save().expect("save manager");

                run_list(&ctx, &ListArgs::default()).expect("table list should succeed");
                return;
            }
            Some("json") => {
                let temp = TempDirGuard::create_in_temp("cli_inst_list_json")
                    .expect("failed to create tempdir");
                let ctx = ctx_in(&temp, LauncherConfig::default(), true);
                save_test_instance("inst-a", "Alpha", "1.21.4", &ctx.dirs.versions_dir());
                save_test_instance("inst-b", "Bravo", "1.20.1", &ctx.dirs.versions_dir());

                run_list(
                    &ctx,
                    &ListArgs {
                        sort: Some(SortByChoice::Name),
                        order: Some(SortOrderChoice::Descending),
                        quiet: false,
                    },
                )
                .expect("JSON list should succeed");
                return;
            }
            Some(other) => panic!("unexpected {ENV_VAR} value: {other}"),
            None => {}
        }

        // 1. Empty instance list emits warning on stderr and nothing on stdout.
        let empty_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "empty")],
            &[],
        )
        .expect("parent should receive subprocess output");
        assert!(String::from_utf8_lossy(&empty_out.stderr).contains("No instances found"));
        let empty_stdout = String::from_utf8_lossy(&empty_out.stdout);
        assert!(
            extract_test_stdout(&empty_stdout, TEST_NAME)
                .trim()
                .is_empty()
        );

        // 2. --quiet prints sorted IDs on stdout without altering saved sort preferences.
        let quiet_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "quiet_sorted")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let quiet_stdout = String::from_utf8_lossy(&quiet_out.stdout);
        let lines: Vec<&str> = extract_test_stdout(&quiet_stdout, TEST_NAME)
            .lines()
            .collect();
        assert_eq!(lines, vec!["inst-a", "inst-b"]);
        assert!(String::from_utf8_lossy(&quiet_out.stderr).trim().is_empty());

        // 3. Human table goes to stderr, leaving stdout clean.
        let table_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "table_stderr")],
            &[],
        )
        .expect("parent should receive subprocess output");
        let table_stderr = String::from_utf8_lossy(&table_out.stderr);
        let table_stdout = String::from_utf8_lossy(&table_out.stdout);
        assert!(
            extract_test_stdout(&table_stdout, TEST_NAME)
                .trim()
                .is_empty(),
            "human table must not be written to stdout, got:\n{table_stdout}"
        );
        assert!(
            table_stderr.contains("Alpha Pack")
                && table_stderr.contains("alpha")
                && table_stderr.contains("1.21.4")
                && table_stderr.contains('*'),
            "expected rendered table on stderr, got:\n{table_stderr}"
        );

        // 4. JSON mode prints sorted array to stdout and nothing to stderr.
        let json_out = craftport_common::test_util::run_in_isolated_subprocess_with_env(
            TEST_NAME,
            ENV_VAR,
            &[(ENV_VAR, "json")],
            &[],
        )
        .expect("parent should receive subprocess output");
        assert!(String::from_utf8_lossy(&json_out.stderr).trim().is_empty());
        let json_stdout = String::from_utf8_lossy(&json_out.stdout);
        let parsed: serde_json::Value =
            serde_json::from_str(extract_test_stdout(&json_stdout, TEST_NAME).trim())
                .expect("expected valid JSON array");
        let arr = parsed.as_array().expect("expected JSON array");
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[0]["id"], "inst-b");
        assert_eq!(arr[1]["id"], "inst-a");
    }

    #[tokio::test]
    async fn test_run_interactive_rejects_non_interactive_context() {
        let ctx = crate::test_util::non_interactive_ctx();

        let err = run_interactive(&ctx)
            .await
            .expect_err("instance interactive mode must fail when context is non-interactive");
        assert_eq!(
            err.to_string(),
            t!(
                "cli-interactive-error-tty-required",
                "Interactive mode requires an interactive terminal"
            )
        );
    }
}
