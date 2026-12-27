// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;

use anyhow::bail;
use comfy_table::{Attribute, Cell, Color, ContentArrangement, Table, presets};
use craftport_core::{CoreError, Instance, InstanceConfig, InstanceManager, ModLoader};
use craftport_i18n::{LocalizedResultExt, t};
use serde::Serialize;

use crate::{
    cli::{
        ActiveArgs, DeleteArgs, InfoArgs, InstanceArgs, InstanceCommand, ListArgs, PathArgs,
        PathKind, RenameArgs,
    },
    commands::CliContext,
    ui,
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

    ctx.output(&output, || {
        ctx.finish_outro(&instance.config.name)?;
        ui::write_stdout(&path.display().to_string())
    })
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
struct InfoOutput {
    active: bool,
    dir: PathBuf,
    #[serde(flatten)]
    config: InstanceConfig,
}

pub fn run_info(ctx: &CliContext, args: &InfoArgs) -> anyhow::Result<()> {
    let mgr = InstanceManager::load(ctx.dirs.versions_dir(), ctx.dirs.config_dir().to_path_buf())
        .localize()?;
    let instance = resolve_instance(&mgr, args.instance.as_deref(), ctx)?;
    let active = mgr.config.active_id.as_deref() == Some(instance.id());

    let output = InfoOutput {
        active,
        dir: instance.dir.clone(),
        config: instance.config.clone(),
    };

    ctx.output(&output, || {
        ctx.finish_outro(&output.config.name)?;

        let active_badge = output
            .active
            .then(|| t!("cli-instance-badge-active", "active"));
        ctx.print_kv(
            &t!("cli-instance-label-id", "ID"),
            &output.config.id,
            active_badge.as_deref(),
        );
        ctx.print_kv(
            &t!("cli-instance-label-name", "Name"),
            &output.config.name,
            None,
        );
        ctx.print_kv(
            &t!("cli-instance-label-version", "Version"),
            &output.config.game_version,
            None,
        );
        ctx.print_kv(
            &t!("cli-instance-label-loader", "Loader"),
            output.config.mod_loader.label(),
            output.config.mod_loader_version.as_deref(),
        );
        ctx.print_kv(
            &t!("cli-instance-label-dir", "Directory"),
            &output.dir.display().to_string(),
            None,
        );

        if output.config.custom_settings {
            if let Some(java) = &output.config.java {
                ctx.print_kv(
                    &t!("cli-instance-label-java", "Java"),
                    &java.display().to_string(),
                    None,
                );
            }
            if let Some(max_mem) = output.config.max_memory_mb {
                ctx.print_kv(
                    &t!("cli-instance-label-memory", "Memory"),
                    &format!("{max_mem} MB"),
                    None,
                );
            }
        }

        Ok(())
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
                ui::write_stdout(&item.id)?;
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

        ui::write_stdout(&table.to_string())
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
