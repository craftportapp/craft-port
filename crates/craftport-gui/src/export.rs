// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::{path::PathBuf, sync::Arc};

use craftport_core::{
    Instance,
    export::{collect_export_files, modpack_loader, resolve_export_mods},
    task::TaskManager,
};
use craftport_minecraft::mrpack::MrpackIndex;
use relm4::tokio;
use tracing::info;

use crate::{app::AppMsg, i18n::LocalizeError, t};

#[derive(Debug, Clone)]
pub struct ExportRequest {
    pub instance: Instance,
    pub name: String,
    pub version_id: String,
    pub summary: Option<String>,
    pub selected: Vec<String>,
    pub output_path: PathBuf,
}

pub fn spawn_mrpack_export(
    tasks: &Arc<TaskManager>,
    client: reqwest::Client,
    req: ExportRequest,
    sender: relm4::Sender<AppMsg>,
) {
    const STAGE_COLLECT: usize = 0;
    const STAGE_RESOLVE: usize = 1;
    const STAGE_PACKAGE: usize = 2;

    let stage_labels = vec![
        t!("export-stage-collect", "Collecting files"),
        t!("export-stage-resolve-mods", "Looking up mods on Modrinth"),
        t!("export-stage-package", "Packaging .mrpack"),
    ];

    let title = t!("tasks-export-modpack", "Export {name}", name = req.name);

    tasks.submit(title, stage_labels, move |task_id, task_mgr| {
        let client = client.clone();
        let req = req.clone();
        let sender = sender.clone();

        async move {
            task_mgr.start_stage(task_id, STAGE_COLLECT);
            // Put it at the beginning to prevent the modloader from running a scan and reverse check in vain
            let loader = modpack_loader(&req.instance).map_err(|e| e.to_i18n())?;

            let instance = req.instance.clone();
            let selected = req.selected.clone();

            let collected =
                tokio::task::spawn_blocking(move || collect_export_files(&instance, &selected))
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_i18n())?;

            task_mgr.start_stage(task_id, STAGE_RESOLVE);
            let resolved = resolve_export_mods(&client, collected.mods)
                .await
                .map_err(|e| e.to_i18n())?;

            task_mgr.start_stage(task_id, STAGE_PACKAGE);
            let mut overrides = collected.overrides;
            overrides.extend(resolved.fallback_overrides);

            let pack_name = req.name.clone();
            let output_path = req.output_path.clone();
            let game_version = req.instance.config.game_version.clone();
            let task_mgr_for_zip = Arc::clone(&task_mgr);

            tokio::task::spawn_blocking(move || -> craftport_core::Result<()> {
                let index = MrpackIndex::new(
                    req.name,
                    req.version_id,
                    req.summary,
                    &game_version,
                    loader.as_ref(),
                    resolved.indexed,
                )?;
                index.write_to_zip(&req.output_path, &overrides, |done, total| {
                    task_mgr_for_zip.update_stage(task_id, STAGE_PACKAGE, done, total, None);
                })?;
                Ok(())
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_i18n())?;

            info!(
                "Exported modpack '{}' to '{}'",
                pack_name,
                output_path.display()
            );

            let _ = sender.send(AppMsg::ShowToast(t!(
                "export-toast-success",
                "Exported {name} successfully",
                name = pack_name
            )));

            Ok(())
        }
    });
}
