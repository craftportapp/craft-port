// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use craftport_minecraft::download::DownloadTask;
use craftport_minecraft::native_patch::NativePatchTable;
use craftport_minecraft::{AssetIndex, DownloadSource, VersionMetadata};
use tracing::{info, warn};

use crate::java::JavaInstallation;
use crate::launch::LaunchCommand;
use crate::native_libs::{NativeLibKind, SystemNativeLibs};
use crate::{Instance, LauncherConfig, LauncherDirs};

use crate::Result;

/// Load version metadata, updating the local copy if Mojang's version has changed
/// Falls back to local cache when offline
/// Skip refreshing metadata if `skip_integrity_check` is enabled.
pub async fn load_version_metadata(
    instance: &Instance,
    client: &reqwest::Client,
    dirs: &LauncherDirs,
    download_source: DownloadSource,
) -> Result<VersionMetadata> {
    if instance.config.skip_integrity_check {
        instance.load_metadata()
    } else {
        instance
            .refresh_and_load_metadata(client, dirs, download_source)
            .await
    }
}

pub fn apply_java_native_patch(
    metadata: &mut VersionMetadata,
    java: &JavaInstallation,
) -> Result<()> {
    if let Some(arch) = java.info.arch {
        if let Some(table) = NativePatchTable::for_arch(arch)? {
            info!(
                "Applying native library patch for {}",
                arch.linux_platform_id()
            );
            metadata.apply_native_patch(table);
        }
    } else {
        warn!(
            "Failed to detect architecture for Java runtime at {}",
            java.path.display()
        );
    }

    Ok(())
}

#[derive(Debug, Clone)]
pub struct AssetSyncPlan {
    pub asset_index: Option<AssetIndex>,
    pub pending_tasks: Vec<DownloadTask>,
}

impl AssetSyncPlan {
    pub fn total_bytes(&self) -> u64 {
        self.pending_tasks
            .iter()
            .fold(0u64, |acc, task| acc.saturating_add(task.size))
    }

    pub fn is_empty(&self) -> bool {
        self.pending_tasks.is_empty()
    }
}

pub async fn plan_asset_sync(
    instance: &Instance,
    metadata: &VersionMetadata,
    client: &reqwest::Client,
    dirs: &LauncherDirs,
    download_source: DownloadSource,
) -> Result<AssetSyncPlan> {
    if instance.config.skip_integrity_check {
        let asset_index = match AssetIndex::load_local(&metadata.asset_index.id, &dirs.assets_dir())
        {
            Ok(asset_index) => Some(asset_index),
            Err(err) => {
                warn!("Failed to load local asset index: {err}");
                None
            }
        };

        Ok(AssetSyncPlan {
            asset_index,
            pending_tasks: Vec::new(),
        })
    } else {
        let asset_index = AssetIndex::fetch_and_verify(
            client,
            &metadata.asset_index,
            &dirs.assets_dir(),
            download_source,
        )
        .await?;

        let tasks = instance.download_tasks(metadata, &asset_index, dirs);
        let tasks = instance.check_integrity(tasks);

        Ok(AssetSyncPlan {
            asset_index: Some(asset_index),
            pending_tasks: tasks,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchWarning {
    VulnerableFreeType { version: String },
}

pub fn prepare_runtime_sync(
    instance: &Instance,
    global_config: &LauncherConfig,
    dirs: &LauncherDirs,
    metadata: &VersionMetadata,
    asset_index: Option<&AssetIndex>,
    is_64bit: bool,
) -> Result<Vec<LaunchWarning>> {
    let auto_lang = if instance.config.custom_settings {
        instance
            .config
            .auto_game_language
            .unwrap_or(global_config.auto_game_language)
    } else {
        global_config.auto_game_language
    };

    let use_system_libs = LaunchCommand::should_use_system_native_libs(instance, global_config);

    instance.prepare_runtime(metadata, asset_index, dirs)?;
    if auto_lang && let Some(asset_index) = asset_index.as_ref() {
        instance.ensure_language(global_config.language, asset_index);
    }

    let libs = if use_system_libs {
        let libs = SystemNativeLibs::detect(is_64bit);
        libs.apply_lwjgl2_overrides(&instance.natives_dir(), is_64bit);
        Some(libs)
    } else {
        None
    };

    let mut warnings = Vec::new();

    // Check whether this version is vulnerable to Minecraft2Shell
    // Check only when system libraries are not used; assume system libraries are safe by default
    let using_system_freetype = libs
        .as_ref()
        .is_some_and(|libs| libs.get(NativeLibKind::FreeType).is_some());

    if !instance.config.disable_default_lwjgl
        && !using_system_freetype
        && let Some(version) = metadata.vulnerable_freetype_version()
    {
        warn!(
            "Instance '{}' uses unpatched org.lwjgl:lwjgl-freetype ({version}); avoid untrusted server resource packs",
            instance.id()
        );

        warnings.push(LaunchWarning::VulnerableFreeType { version });
    }

    Ok(warnings)
}
