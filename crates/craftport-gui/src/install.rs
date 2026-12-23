// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use craftport_common::{
    arch::Arch,
    download::{Checksum, download_file},
    fs::TempDirGuard,
};
use craftport_core::{
    CoreError, Instance, LauncherConfig, LauncherDirs, ModLoader,
    java::{
        JavaInstallation, JavaSource, ManagedJavaVersion,
        download::{JavaProvider, extract_java, fetch_package},
        probe_java_with_source,
    },
    launch,
    manager::InstanceManager,
    task::{ProgressUnit, TaskId, TaskManager},
};
use craftport_minecraft::{
    AssetFile, AssetIndex, AssetItemData, AssetVersion, MetaLoader, MetaLoaderEntry,
    MinecraftError, ModpackLoader, ModpackManifest, VERSION_MANIFEST_URL, VersionEntry,
    VersionManifest, VersionMetadata,
    download::{DownloadProgress, DownloadTask, download_file_with_progress},
    forge::{self, ForgeManifest, ModernInstallProfile, NeoForgeManifest},
    native_patch::NativePatchTable,
};

use parking_lot::Mutex;
use relm4::{
    SharedState,
    tokio::{self},
};
use tracing::{info, warn};

use crate::{app::AppMsg, i18n::LocalizeError, pages::installer::asset_config::InstallTarget, t};

pub struct InstallContext {
    pub mgr: Arc<SharedState<InstanceManager>>,
    pub client: reqwest::Client,
    pub bulk_client: reqwest::Client,
    pub dirs: LauncherDirs,
    pub config: Arc<SharedState<LauncherConfig>>,
    pub active_install: Arc<Mutex<Option<String>>>,
}

#[derive(Debug, Clone)]
struct CoreInstallStages {
    metadata: usize,
    asset_index: usize,
    download: usize,
    runtime: usize,
}

struct CoreInstallEnv {
    client: reqwest::Client,
    bulk_client: reqwest::Client,
    dirs: LauncherDirs,
    global_config: LauncherConfig,
    task_id: TaskId,
    task_mgr: Arc<TaskManager>,
}

/// The context used during the installation phase
struct InstallerPostContext {
    installer_path: PathBuf,
    temp_dir: PathBuf,
    modern: Option<ModernInstallProfile>,
}

impl Drop for InstallerPostContext {
    fn drop(&mut self) {
        // Clean up the temporary files generated
        let _ = std::fs::remove_dir_all(&self.temp_dir);
    }
}

#[derive(Debug, Clone)]
pub enum ModpackInstallSource {
    Online(AssetFile),
    Local(PathBuf),
}

/// Install Fabric or Quilt
async fn install_fabric(
    env: &CoreInstallEnv,
    instance: &Instance,
    metadata: &mut VersionMetadata,
    loader_json_path: &Path,
) -> Result<(), String> {
    let mod_loader = instance.config.mod_loader;
    let meta_loader = match mod_loader {
        ModLoader::Quilt => MetaLoader::Quilt,
        _ => MetaLoader::Fabric,
    };

    if let Some(loader_ver) = &instance.config.mod_loader_version {
        let patch = MetaLoaderEntry::fetch_profile(
            meta_loader,
            &env.client,
            &instance.config.game_version,
            loader_ver,
            loader_json_path,
            env.global_config.download_source,
        )
        .await
        .map_err(|e| e.to_i18n())?;

        metadata.apply_patch(patch);
    } else {
        warn!(
            "Mod loader {} is configured without loader version for instance {}",
            mod_loader.label(),
            instance.id(),
        );
    }

    Ok(())
}

/// Install Forge or NeoForge
async fn install_forge(
    env: &CoreInstallEnv,
    instance: &Instance,
    metadata: &mut VersionMetadata,
    loader_json_path: &Path,
    installer_context: &mut Option<InstallerPostContext>,
) -> Result<(), String> {
    let loader = instance.config.mod_loader;
    if let Some(loader_ver) = &instance.config.mod_loader_version {
        let raw_url = match loader {
            ModLoader::NeoForge => NeoForgeManifest::download_url(loader_ver),
            _ => ForgeManifest::download_url(loader_ver),
        };

        let url = env.global_config.download_source.rewrite_url(&raw_url);

        let temp_dir = std::env::temp_dir().join(format!(
            "craft-port-{}-{}",
            loader.label().to_ascii_lowercase(),
            instance.id()
        ));

        tokio::fs::create_dir_all(&temp_dir)
            .await
            .map_err(|e| format!("Failed to create temp dir: {e}"))?;

        let installer_path = temp_dir.join("installer.jar");

        forge::download_installer(&env.bulk_client, &url, &installer_path)
            .await
            .map_err(|e| e.to_i18n())?;

        let installer =
            forge::extract_installer(&installer_path, &env.dirs.libraries_dir(), &temp_dir)
                .map_err(|e| e.to_i18n())?;

        // Save as loader.json
        let patch_json =
            serde_json::to_string_pretty(&installer.patch).map_err(|e| e.to_string())?;
        tokio::fs::write(loader_json_path, patch_json)
            .await
            .map_err(|e| e.to_string())?;

        metadata.apply_patch(installer.patch);

        // Add processor dependency library
        if let Some(modern) = &installer.modern {
            metadata.libraries.extend(modern.libraries.clone());
        }

        *installer_context = Some(InstallerPostContext {
            installer_path,
            temp_dir,
            modern: installer.modern,
        });
    } else {
        warn!(
            "Mod loader {} is configured without loader version for instance {}",
            loader.label(),
            instance.id()
        );
    }

    Ok(())
}

struct InstallGuard {
    active_install: Arc<Mutex<Option<String>>>,
    instance: Instance,
    completed: bool,
}

impl InstallGuard {
    /// Attempt to perform instance installation tasks
    /// Ensures that there will only be one instance installation task at the same time
    fn acquire(
        active_install: &Arc<Mutex<Option<String>>>,
        instance: &Instance,
    ) -> Result<Self, String> {
        let mut active = active_install.lock();
        if active.is_some() {
            return Err(t!(
                "install-error-already-in-progress",
                "Another installation is already in progress"
            ));
        }

        if instance.dir.exists() {
            return Err(CoreError::InstanceAlreadyExists {
                id: instance.id().to_owned(),
            }
            .to_i18n());
        }
        std::fs::create_dir_all(&instance.dir).map_err(|e| e.to_string())?;
        if let Err(err) = instance.mark_installing() {
            let _ = instance.delete();
            return Err(err.to_i18n());
        }
        *active = Some(instance.id().to_owned());
        Ok(Self {
            active_install: Arc::clone(active_install),
            instance: instance.clone(),
            completed: false,
        })
    }
}

/// Automatically release active and clean the file if it fails.
impl Drop for InstallGuard {
    fn drop(&mut self) {
        let mut active = self.active_install.lock();

        // Only release the slot if it still belongs to this install, preventing a
        // rejected or duplicate task from clearing another running installation's lock.
        if active.as_deref() == Some(self.instance.id()) {
            *active = None;
        }

        drop(active);

        if !self.completed && self.instance.has_install_mark() {
            let _ = self.instance.delete();
        }
    }
}

/// Download a batch of tasks concurrently and forward file-count progress to a task stage.
async fn download_tasks_with_progress(
    env: &CoreInstallEnv,
    tasks: Vec<DownloadTask>,
    stage_idx: usize,
) -> Result<(), String> {
    env.task_mgr.start_stage(env.task_id, stage_idx);
    // Create a channel to obtain and asynchronously send download progress.
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<DownloadProgress>();

    let mgr_prog = Arc::clone(&env.task_mgr);
    let task_id = env.task_id;

    let forward_handle = tokio::spawn(async move {
        while let Some(prog) = rx.recv().await {
            let done = prog.completed_files as u64;
            let total = prog.total_files as u64;
            mgr_prog.update_stage(task_id, stage_idx, done, total, None);
        }
    });

    let result = craftport_minecraft::download::download_all(
        &env.client,
        &env.bulk_client,
        tasks,
        env.global_config.download_source,
        env.global_config.max_concurrent_downloads,
        Some(tx),
    )
    .await
    .map_err(|e| e.to_i18n());
    // Ownership of tx has already been moved; tx will be dropped once the download completes.
    let _ = forward_handle.await;

    result
}

async fn apply_mod_loader(
    env: &CoreInstallEnv,
    instance: &Instance,
    metadata: &mut VersionMetadata,
    loader_json_path: &Path,
) -> Result<Option<InstallerPostContext>, String> {
    let mut installer_context = None;

    // Handle mod loader
    match instance.config.mod_loader {
        ModLoader::Vanilla => {}
        ModLoader::Fabric | ModLoader::Quilt => {
            install_fabric(env, instance, metadata, loader_json_path).await?
        }
        ModLoader::Forge | ModLoader::NeoForge => {
            install_forge(
                env,
                instance,
                metadata,
                loader_json_path,
                &mut installer_context,
            )
            .await?
        }
    }

    Ok(installer_context)
}

/// Patches native libraries for non-x86_64 architectures to avoid downloading unused arch files.
fn apply_native_patch(
    instance: &Instance,
    global_config: &LauncherConfig,
    metadata: &mut VersionMetadata,
) -> Result<(), String> {
    let target_arch = launch::select_java(instance, global_config, metadata)
        .ok()
        .and_then(|selection| selection.into_java().info.arch)
        .or_else(Arch::current);

    if let Some(arch) = target_arch
        && let Some(table) = NativePatchTable::for_arch(arch).map_err(|e| e.to_i18n())?
    {
        info!(
            "Applying native library patch for {}",
            arch.linux_platform_id()
        );
        metadata.apply_native_patch(table);
    }

    Ok(())
}

async fn run_forge_processors(
    env: &CoreInstallEnv,
    instance: &Instance,
    metadata: &VersionMetadata,
    client_jar: &Path,
    installer_context: Option<InstallerPostContext>,
) -> Result<(), String> {
    if let Some(ctx) = installer_context
        && let Some(modern) = &ctx.modern
    {
        let java = launch::select_java(instance, &env.global_config, metadata)
            .map_err(|e| e.to_i18n())?
            .into_java();

        modern
            .run_processors(
                &java.path,
                &ctx.installer_path,
                client_jar,
                &env.dirs.libraries_dir(),
                &ctx.temp_dir,
            )
            .await
            .map_err(|e| e.to_i18n())?;
    }

    Ok(())
}

/// Run the shared core installation pipeline:
/// metadata + mod loader -> asset index -> game file downloads -> runtime & processors.
async fn install_game_core(
    env: &CoreInstallEnv,
    instance: &Instance,
    entry: &VersionEntry,
    stages: CoreInstallStages,
) -> Result<(), String> {
    let download_source = env.global_config.download_source;

    // Fetch metadata
    env.task_mgr.start_stage(env.task_id, stages.metadata);

    let mut metadata = instance
        .fetch_metadata(&env.client, entry, &env.dirs, download_source)
        .await
        .map_err(|e| e.to_i18n())?;

    let installer_context =
        apply_mod_loader(env, instance, &mut metadata, &instance.loader_json()).await?;

    apply_native_patch(instance, &env.global_config, &mut metadata)?;

    // Fetch asset index
    env.task_mgr.start_stage(env.task_id, stages.asset_index);

    let asset_index = AssetIndex::fetch_and_verify(
        &env.client,
        &metadata.asset_index,
        &env.dirs.assets_dir(),
        download_source,
    )
    .await
    .map_err(|e| e.to_i18n())?;

    // Collect download tasks
    let tasks = instance.download_tasks(&metadata, &asset_index, &env.dirs);
    download_tasks_with_progress(env, tasks, stages.download).await?;

    env.task_mgr.start_stage(env.task_id, stages.runtime);

    let inst_c = instance.clone();
    let dirs_c = env.dirs.clone();

    let metadata_c = metadata.clone();

    // Prepare runtime

    // Don't put it in spawn_blocking, otherwise InstallGuard::drop and prepare_runtime will race.
    inst_c
        .prepare_runtime(&metadata_c, Some(&asset_index), &dirs_c)
        .map_err(|e| e.to_i18n())?;

    // handle.abort() will only take effect in the next .await
    // If click Cancel in Prepare runtime, without this line,
    // the configuration file will be written directly.
    tokio::task::yield_now().await;

    // Run the forge processors (1.13+)
    run_forge_processors(
        env,
        instance,
        &metadata,
        &instance.client_jar(),
        installer_context,
    )
    .await?;

    Ok(())
}

/// Persist config, clear the install mark, release the guard, and refresh the instance list.
fn finalize_install(
    mut guard: InstallGuard,
    instance: &Instance,
    instance_mgr: &Arc<SharedState<InstanceManager>>,
) -> Result<(), String> {
    // Successfully installed, write craftport.toml and refresh the list
    instance.save_config().map_err(|e| e.to_i18n())?;
    instance.clear_installing().map_err(|e| e.to_i18n())?;
    guard.completed = true;
    // Release immediately installing = false (completed, directory will not be deleted)
    drop(guard);
    instance_mgr
        .write()
        .refresh(false)
        .map_err(|e| e.to_i18n())?;
    Ok(())
}

pub fn spawn_install(
    tasks: &Arc<TaskManager>,
    instance: Instance,
    entry: VersionEntry,
    ctx: InstallContext,
) {
    let stage_labels = vec![
        t!("install-stage-fetching-metadata", "Fetching metadata"),
        t!("install-stage-fetching-asset-index", "Fetching asset index"),
        t!("install-stage-downloading-files", "Downloading files"),
        t!("install-stage-preparing-runtime", "Preparing runtime"),
    ];
    const STAGES: CoreInstallStages = CoreInstallStages {
        metadata: 0,
        asset_index: 1,
        download: 2,
        runtime: 3,
    };

    tasks.submit(
        t!(
            "tasks-install-instance",
            "Install {version}",
            version = instance.config.name,
        ),
        stage_labels,
        move |task_id, task_mgr| {
            let instance = instance.clone();
            let entry = entry.clone();
            let instance_mgr = Arc::clone(&ctx.mgr);
            let active_install = Arc::clone(&ctx.active_install);
            // Each retry task uses the latest configuration file
            // If the player switches the download source, it can also ensure that the latest download source is used.
            let env = CoreInstallEnv {
                client: ctx.client.clone(),
                bulk_client: ctx.bulk_client.clone(),
                dirs: ctx.dirs.clone(),
                global_config: ctx.config.read().clone(),
                task_id,
                task_mgr,
            };

            async move {
                let guard = InstallGuard::acquire(&active_install, &instance)?;
                install_game_core(&env, &instance, &entry, STAGES).await?;
                finalize_install(guard, &instance, &instance_mgr)
            }
        },
    );
}

async fn prepare_modpack_source(
    env: &CoreInstallEnv,
    source: &ModpackInstallSource,
    instance_id: &str,
) -> Result<(PathBuf, ModpackManifest, Option<TempDirGuard>), String> {
    match source {
        ModpackInstallSource::Local(path) => {
            let manifest = ModpackManifest::parse_from_zip(path).map_err(|e| e.to_i18n())?;
            Ok((path.clone(), manifest, None))
        }
        ModpackInstallSource::Online(file) => {
            const STAGE_DOWNLOAD_MODPACK: usize = 0;

            env.task_mgr
                .set_stage_unit(env.task_id, STAGE_DOWNLOAD_MODPACK, ProgressUnit::Bytes);
            env.task_mgr
                .start_stage(env.task_id, STAGE_DOWNLOAD_MODPACK);

            // Wrap immediately so any subsequent download/parse failure or cancellation cleans up temp_dir.
            let prefix = format!("craft-port-modpack-{instance_id}");
            let guard = TempDirGuard::create_in_temp(&prefix).map_err(|source| {
                craftport_minecraft::MinecraftError::Io {
                    path: PathBuf::from(prefix),
                    source,
                }
                .to_i18n()
            })?;

            let temp_dir = guard.path();

            tokio::fs::create_dir_all(temp_dir)
                .await
                .map_err(|source| {
                    craftport_minecraft::MinecraftError::Io {
                        path: temp_dir.to_path_buf(),
                        source,
                    }
                    .to_i18n()
                })?;

            let archive_path = temp_dir.join("pack.zip");
            let task = DownloadTask {
                name: file.filename.clone(),
                url: file.url.clone(),
                destination: archive_path.clone(),
                sha1: file.sha1.clone().unwrap_or_default(),
                size: file.size,
            };

            download_file_with_progress(
                &env.bulk_client,
                &task,
                env.global_config.download_source,
                |done, total| {
                    env.task_mgr.update_stage(
                        env.task_id,
                        STAGE_DOWNLOAD_MODPACK,
                        done,
                        total,
                        None,
                    );
                },
            )
            .await
            .map_err(|e| e.to_i18n())?;

            let manifest =
                ModpackManifest::parse_from_zip(&archive_path).map_err(|e| e.to_i18n())?;

            Ok((archive_path, manifest, Some(guard)))
        }
    }
}

async fn resolve_modpack_metadata(
    env: &CoreInstallEnv,
    manifest: &ModpackManifest,
    instance: &mut Instance,
    metadata_stage: usize,
) -> Result<VersionEntry, String> {
    env.task_mgr.start_stage(env.task_id, metadata_stage);
    let download_source = env.global_config.download_source;
    let version_manifest = VersionManifest::fetch_with_cache(
        &env.client,
        VERSION_MANIFEST_URL,
        env.dirs.cache_dir(),
        download_source,
        false,
    )
    .await
    .map_err(|e| e.to_i18n())?;

    let entry = version_manifest
        .find_version(&manifest.game_version)
        .ok_or(
            MinecraftError::VersionNotFound {
                version_id: manifest.game_version.clone(),
            }
            .to_i18n(),
        )?;

    instance.config.game_version = manifest.game_version.clone();

    let (loader, loader_ver) = match &manifest.loader {
        None => (ModLoader::Vanilla, None),
        Some(ModpackLoader::Fabric(v)) => (ModLoader::Fabric, Some(v.clone())),
        Some(ModpackLoader::Quilt(v)) => (ModLoader::Quilt, Some(v.clone())),
        Some(ModpackLoader::Forge(raw)) => {
            let forge_manifest = ForgeManifest::fetch_with_cache(
                &env.client,
                env.dirs.cache_dir(),
                download_source,
                false,
            )
            .await
            .map_err(|e| e.to_i18n())?;

            let v = forge_manifest
                .resolve_version(&manifest.game_version, raw)
                .ok_or_else(|| {
                    t!(
                        "install-error-resolve-forge-version",
                        "Failed to resolve forge version {raw}",
                        raw = raw
                    )
                })?;

            (ModLoader::Forge, Some(v))
        }
        Some(ModpackLoader::NeoForge(raw)) => {
            let neoforge_manifest = NeoForgeManifest::fetch_with_cache(
                &env.client,
                &manifest.game_version,
                env.dirs.cache_dir(),
                download_source,
                false,
            )
            .await
            .map_err(|e| e.to_i18n())?;

            let v = neoforge_manifest
                .resolve_version(&manifest.game_version, raw)
                .ok_or_else(|| {
                    t!(
                        "install-error-resolve-neoforge-version",
                        "Failed to resolve neoforge version {raw}",
                        raw = raw,
                    )
                })?;

            (ModLoader::NeoForge, Some(v))
        }
    };

    instance.config.version_type = Some(entry.version_type);
    instance.config.mod_loader = loader;
    instance.config.mod_loader_version = loader_ver;

    Ok(entry.clone())
}

pub fn spawn_modpack_install(
    tasks: &Arc<TaskManager>,
    instance_id: String,
    instance_name: String,
    source: ModpackInstallSource,
    ctx: InstallContext,
    sender: relm4::Sender<AppMsg>,
) {
    let mut stage_labels = Vec::with_capacity(8);
    let (core_stages, stage_resolve_modpack, stage_modpack_files, stage_overrides) = {
        let mut add_stage = |label: String| -> usize {
            let idx = stage_labels.len();
            stage_labels.push(label);
            idx
        };

        if matches!(source, ModpackInstallSource::Online(_)) {
            add_stage(t!(
                "install-stage-downloading-modpack",
                "Downloading modpack"
            ));
        }

        let metadata = add_stage(t!("install-stage-fetching-metadata", "Fetching metadata"));
        let asset_index = add_stage(t!(
            "install-stage-fetching-asset-index",
            "Fetching asset index"
        ));
        let download = add_stage(t!("install-stage-downloading-files", "Downloading files"));
        let runtime = add_stage(t!("install-stage-preparing-runtime", "Preparing runtime"));
        let core_stages = CoreInstallStages {
            metadata,
            asset_index,
            download,
            runtime,
        };
        let stage_resolve_modpack = add_stage(t!(
            "install-stage-resolving-modpack-files",
            "Resolving modpack files"
        ));
        let stage_modpack_files = add_stage(t!(
            "install-stage-downloading-modpack-files",
            "Downloading modpack files"
        ));
        let stage_overrides =
            add_stage(t!("install-stage-applying-overrides", "Applying overrides"));

        (
            core_stages,
            stage_resolve_modpack,
            stage_modpack_files,
            stage_overrides,
        )
    };

    tasks.submit(
        t!(
            "tasks-install-instance",
            "Install {version}",
            version = instance_name
        ),
        stage_labels,
        move |task_id, task_mgr| {
            let core_stages = core_stages.clone();
            let instance_name = instance_name.clone();
            let instance_id = instance_id.clone();
            let source = source.clone();
            let instance_mgr = Arc::clone(&ctx.mgr);
            let active_install = Arc::clone(&ctx.active_install);
            let sender = sender.clone();
            let env = CoreInstallEnv {
                client: ctx.client.clone(),
                bulk_client: ctx.bulk_client.clone(),
                dirs: ctx.dirs.clone(),
                global_config: ctx.config.read().clone(),
                task_id,
                task_mgr,
            };

            async move {
                let mut instance =
                    Instance::new(&instance_id, &instance_name, "", &env.dirs.versions_dir())
                        .map_err(|e| e.to_i18n())?;

                instance.config.is_modpack = true;

                let guard = InstallGuard::acquire(&active_install, &instance)?;

                let (modpack_path, manifest, _temp_guard) =
                    prepare_modpack_source(&env, &source, instance.id()).await?;

                let entry =
                    resolve_modpack_metadata(&env, &manifest, &mut instance, core_stages.metadata)
                        .await?;

                install_game_core(&env, &instance, &entry, core_stages).await?;

                env.task_mgr.start_stage(env.task_id, stage_resolve_modpack);

                let resolution = manifest
                    .resolve_files(&env.client, true)
                    .await
                    .map_err(|e| e.to_i18n())?;

                // Per CurseForge API guidelines, third-party automated downloads are disabled
                // for these files. Yielding to manual browser redirection to ensure users
                // properly visit the official web portal for each individual dependency.
                if resolution.has_manual_files() {
                    warn!(
                        "Modpack '{}' has {} file(s) requiring manual download",
                        instance.id(),
                        resolution.manual_files.len(),
                    );

                    for file in &resolution.manual_files {
                        let name = file
                            .file_name
                            .as_deref()
                            .or(file.project_name.as_deref())
                            .unwrap_or("unknown");
                        warn!(
                            project_id = file.project_id,
                            file_id = file.file_id,
                            target_dir = %file.target_dir,
                            url = %file.page_url,
                            "Manual download required for '{name}'",
                        );
                    }
                }

                let modpack_tasks = resolution.download_tasks(instance.game_dir());

                download_tasks_with_progress(&env, modpack_tasks, stage_modpack_files).await?;

                // Apply overrides last so pack customizations take precedence over downloaded files.
                env.task_mgr.start_stage(env.task_id, stage_overrides);
                manifest
                    .extract_overrides(&modpack_path, instance.game_dir())
                    .map_err(|e| e.to_i18n())?;

                // Ensure cancellation takes effect before persisting config and marking complete.
                tokio::task::yield_now().await;

                // Scan first to check whether `overrides` already includes files that need manual download
                let remaining_manual = if resolution.has_manual_files() {
                    let game_dir = instance.game_dir().to_path_buf();
                    let missing = relm4::tokio::task::spawn_blocking(move || {
                        craftport_core::manual::find_missing(&game_dir, &resolution.manual_files)
                            .map_err(|e| e.to_i18n())
                    })
                    .await
                    .map_err(|e| e.to_string())??;

                    if !missing.is_empty() {
                        craftport_core::manual::save(instance.game_dir(), &missing)
                            .map_err(|e| e.to_i18n())?;
                    }
                    missing
                } else {
                    Vec::new()
                };

                finalize_install(guard, &instance, &instance_mgr)?;

                if !remaining_manual.is_empty() {
                    let _ = sender.send(AppMsg::OpenManualDownloads {
                        instance_id: instance.id().to_string(),
                        launch_after: false,
                    });
                }

                Ok(())
            }
        },
    );
}

pub fn spawn_asset_download(
    tasks: &Arc<TaskManager>,
    item: AssetItemData,
    version: AssetVersion,
    target: InstallTarget,
    client: reqwest::Client,
    config: Arc<SharedState<LauncherConfig>>,
) {
    let Some(file) = version.primary_file.clone() else {
        return;
    };

    let dest_dir = match target {
        InstallTarget::CustomDir(dir) => dir,
        InstallTarget::Instance(inst) => match inst.asset_dir(item.project_type) {
            Some(dir) => dir,
            None => {
                return;
            }
        },
    };

    let download_task = DownloadTask {
        name: file.filename.clone(),
        url: file.url,
        destination: dest_dir.join(&file.filename),
        sha1: file.sha1.unwrap_or_default(),
        size: file.size,
    };

    let stage_labels = vec![t!("install-stage-downloading-files", "Downloading files")];
    const STAGE_DOWNLOAD: usize = 0;

    tasks.submit(
        t!("tasks-download-asset", "Download {name}", name = item.title),
        stage_labels,
        move |task_id, task_mgr| {
            let client = client.clone();
            let download_task = download_task.clone();
            let download_source = config.read().download_source;

            async move {
                task_mgr.set_stage_unit(task_id, STAGE_DOWNLOAD, ProgressUnit::Bytes);

                task_mgr.start_stage(task_id, STAGE_DOWNLOAD);

                download_file_with_progress(
                    &client,
                    &download_task,
                    download_source,
                    |done, total: u64| {
                        task_mgr.update_stage(task_id, STAGE_DOWNLOAD, done, total, None);
                    },
                )
                .await
                .map_err(|e| e.to_i18n())?;
                Ok(())
            }
        },
    );
}

pub fn spawn_java_install(
    tasks: &Arc<TaskManager>,
    version: ManagedJavaVersion,
    provider: JavaProvider,
    ctx: InstallContext,
    sender: relm4::Sender<AppMsg>,
) {
    const STAGE_METADATA: usize = 0;
    const STAGE_DOWNLOAD: usize = 1;
    const STAGE_EXTRACT: usize = 2;

    let stage_labels = vec![
        t!("install-stage-fetching-metadata", "Fetching metadata"),
        t!("install-stage-downloading-java", "Downloading Java runtime"),
        t!("install-stage-extracting-java", "Extracting Java runtime"),
    ];

    let title = t!(
        "tasks-install-java",
        "Install Java {major} ({provider})",
        major = version.major(),
        provider = provider.title()
    );

    let InstallContext {
        client,
        bulk_client,
        dirs,
        config,
        ..
    } = ctx;

    tasks.submit(title, stage_labels, move |task_id, task_mgr| {
        let client = client.clone();
        let bulk_client = bulk_client.clone();
        let dirs = dirs.clone();
        let config = Arc::clone(&config);
        let sender = sender.clone();

        async move {
            task_mgr.start_stage(task_id, STAGE_METADATA);
            let pkg = fetch_package(&client, version, provider)
                .await
                .map_err(|e| e.to_i18n())?;

            let target_dir = dirs
                .runtimes_dir()
                .join(provider.as_str())
                .join(version.major().to_string());

            task_mgr.start_stage(task_id, STAGE_DOWNLOAD);
            let temp =
                TempDirGuard::create_in_temp(&format!("craft-port-java-{}", version.major()))
                    .map_err(|e| e.to_string())?;
            let archive_path = temp.path().join("runtime.tar.gz");
            let reporter = task_mgr.stage_reporter(task_id, STAGE_DOWNLOAD);

            download_file(
                &bulk_client,
                &pkg.url,
                &archive_path,
                pkg.size,
                pkg.sha256.map(Checksum::Sha256),
                Some(&reporter),
            )
            .await
            .map_err(|e| e.to_i18n())?;

            task_mgr.start_stage(task_id, STAGE_EXTRACT);
            let java =
                tokio::task::spawn_blocking(move || -> craftport_core::Result<JavaInstallation> {
                    let _temp = temp;
                    let java_bin = extract_java(&archive_path, &target_dir)?;
                    let java_bin = std::fs::canonicalize(&java_bin).unwrap_or(java_bin);
                    probe_java_with_source(&java_bin, JavaSource::Managed)
                })
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_i18n())?;

            let mut cfg = config.write();
            cfg.add_java(java);
            if let Err(err) = cfg.save(&dirs.config_file()) {
                warn!("Failed to save config after Java install: {err}");
            }
            drop(cfg);

            let _ = sender.send(AppMsg::ShowToast(t!(
                "java-install-success",
                "Java {major} installed",
                major = version.major()
            )));

            Ok(())
        }
    });
}

struct ModifyGuard {
    active_install: Arc<Mutex<Option<String>>>,
    instance: Instance,
}

impl ModifyGuard {
    /// Attempt to perform instance installation / modify tasks
    /// Ensures that there will only be one instance installation / modify task at the same time
    fn acquire(
        active_install: &Arc<Mutex<Option<String>>>,
        instance: &Instance,
    ) -> Result<Self, String> {
        let mut active = active_install.lock();
        if active.is_some() {
            return Err(t!(
                "install-error-already-in-progress",
                "Another installation is already in progress"
            ));
        }

        if !instance.dir.exists() {
            return Err(CoreError::InstanceNotFound {
                id: instance.id().to_owned(),
            }
            .to_i18n());
        }

        let staging = instance.modify_staging_dir();

        if staging.exists() {
            std::fs::remove_dir_all(&staging).map_err(|source| {
                CoreError::Io {
                    path: staging.clone(),
                    source,
                }
                .to_i18n()
            })?;
        }

        std::fs::create_dir_all(&staging).map_err(|source| {
            CoreError::Io {
                path: staging,
                source,
            }
            .to_i18n()
        })?;

        *active = Some(instance.id().to_owned());
        Ok(Self {
            active_install: Arc::clone(active_install),
            instance: instance.clone(),
        })
    }
}

/// Automatically release active and clean the file if it fails.
impl Drop for ModifyGuard {
    fn drop(&mut self) {
        let mut active = self.active_install.lock();

        // Only release the slot if it still belongs to this install, preventing a
        // rejected or duplicate task from clearing another running installation's lock.
        if active.as_deref() == Some(self.instance.id()) {
            *active = None;
        }

        drop(active);

        let _ = std::fs::remove_dir_all(self.instance.modify_staging_dir());
    }
}

#[derive(Debug, Clone)]
pub struct ModifyInstanceRequest {
    pub instance_id: String,
    /// `Some` indicates switching the Minecraft version.
    pub game_version: Option<VersionEntry>,
    pub mod_loader: ModLoader,
    pub mod_loader_version: Option<String>,
}

fn remove_file_if_exists(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(CoreError::Io {
            path: path.to_path_buf(),
            source,
        }
        .to_i18n()),
    }
}

pub fn spawn_modify_instance(
    tasks: &Arc<TaskManager>,
    req: ModifyInstanceRequest,
    ctx: InstallContext,
) {
    let (instance_name, version_changed) = ctx
        .mgr
        .read()
        .instance(&req.instance_id)
        .map(|inst| {
            let changed = req
                .game_version
                .as_ref()
                .is_some_and(|entry| entry.id != inst.config.game_version);
            (inst.config.name.clone(), changed)
        })
        .unwrap_or_else(|| (req.instance_id.clone(), req.game_version.is_some()));

    let is_vanilla = req.mod_loader == ModLoader::Vanilla;

    let stage_labels = if version_changed {
        vec![
            t!("install-stage-fetching-metadata", "Fetching metadata"),
            t!("install-stage-fetching-asset-index", "Fetching asset index"),
            t!("install-stage-downloading-files", "Downloading files"),
            t!("install-stage-applying-changes", "Applying changes"),
        ]
    } else if is_vanilla {
        vec![t!("install-stage-applying-changes", "Applying changes")]
    } else {
        vec![
            t!("install-stage-fetching-metadata", "Fetching metadata"),
            t!("install-stage-downloading-files", "Downloading files"),
            t!("install-stage-applying-changes", "Applying changes"),
        ]
    };

    //To prevent the old configuration from overwriting the new one, use direct prohibition of retries.
    tasks.submit_once(
        t!(
            "tasks-modify-instance",
            "Modify {name}",
            name = instance_name,
        ),
        stage_labels,
        move |task_id, task_mgr| {
            let req = req.clone();
            let instance_mgr = Arc::clone(&ctx.mgr);
            let active_install = Arc::clone(&ctx.active_install);
            let env = CoreInstallEnv {
                client: ctx.client.clone(),
                bulk_client: ctx.bulk_client.clone(),
                dirs: ctx.dirs.clone(),
                global_config: ctx.config.read().clone(),
                task_id,
                task_mgr,
            };

            async move {
                let mut target = instance_mgr
                    .read()
                    .instance(&req.instance_id)
                    .cloned()
                    .ok_or_else(|| {
                        CoreError::InstanceNotFound {
                            id: req.instance_id.clone(),
                        }
                        .to_i18n()
                    })?;

                let new_entry = req.game_version.as_ref().filter(|_| version_changed);
                if let Some(entry) = new_entry {
                    target.config.game_version = entry.id.clone();
                    target.config.version_type = Some(entry.version_type);
                }

                target.config.mod_loader = req.mod_loader;
                target.config.mod_loader_version = match req.mod_loader {
                    ModLoader::Vanilla => None,
                    _ => req.mod_loader_version.clone(),
                };

                let guard = ModifyGuard::acquire(&active_install, &target)?;

                let runtime_refresh = if !version_changed
                    && target.config.mod_loader == ModLoader::Vanilla
                {
                    env.task_mgr.start_stage(env.task_id, 0);

                    // Vanilla: just deleting loader.json did the trick.
                    // Good thing we kept the metadata JSON untouched from day one.
                    let loader_json = target.loader_json();
                    remove_file_if_exists(&loader_json)?;

                    None
                } else {
                    let stage_metadata: usize = 0;
                    let stage_asset_index: usize = 1;
                    let stage_download: usize = if version_changed { 2 } else { 1 };
                    let stage_apply: usize = if version_changed { 3 } else { 2 };

                    let staging_dir = target.modify_staging_dir();
                    let staged_version_json = staging_dir.join(format!("{}.json", target.id()));
                    let staged_client_jar = staging_dir.join(format!("{}.jar", target.id()));
                    let staged_loader_json = staging_dir.join("loader.json");

                    env.task_mgr.start_stage(env.task_id, stage_metadata);

                    let mut metadata = if let Some(entry) = new_entry {
                        VersionMetadata::fetch_and_verify_to_path(
                            &env.client,
                            entry,
                            env.global_config.download_source,
                            &staged_version_json,
                        )
                        .await
                        .map_err(|e| e.to_i18n())?
                    } else {
                        target.load_vanilla_metadata().map_err(|e| e.to_i18n())?
                    };

                    let installer_context =
                        apply_mod_loader(&env, &target, &mut metadata, &staged_loader_json).await?;
                    // Just run through the installation flow again and it'll be fine;
                    // mod loaders don't modify the vanilla jar.

                    apply_native_patch(&target, &env.global_config, &mut metadata)?;

                    let asset_index = if version_changed {
                        env.task_mgr.start_stage(env.task_id, stage_asset_index);
                        Some(
                            AssetIndex::fetch_and_verify(
                                &env.client,
                                &metadata.asset_index,
                                &env.dirs.assets_dir(),
                                env.global_config.download_source,
                            )
                            .await
                            .map_err(|e| e.to_i18n())?,
                        )
                    } else {
                        None
                    };

                    let mut download_tasks =
                        metadata.library_download_tasks(&env.dirs.libraries_dir());

                    if let Some(asset_index) = &asset_index {
                        let mut client_task =
                            metadata.client_download_task(target.id(), &env.dirs.versions_dir());
                        client_task.destination = staged_client_jar.clone();
                        download_tasks.push(client_task);
                        download_tasks
                            .extend(asset_index.asset_download_tasks(&env.dirs.assets_dir()));
                    } else if matches!(
                        target.config.mod_loader,
                        ModLoader::Forge | ModLoader::NeoForge
                    ) && !target.client_jar().exists()
                    {
                        download_tasks.push(
                            metadata.client_download_task(target.id(), &env.dirs.versions_dir()),
                        );
                    }

                    download_tasks_with_progress(&env, download_tasks, stage_download).await?;

                    env.task_mgr.start_stage(env.task_id, stage_apply);

                    let client_jar = if version_changed {
                        staged_client_jar.clone()
                    } else {
                        target.client_jar()
                    };

                    run_forge_processors(&env, &target, &metadata, &client_jar, installer_context)
                        .await?;

                    // Last cancellation point before atomic commit.
                    tokio::task::yield_now().await;

                    if version_changed {
                        let version_json = target.version_json();
                        std::fs::rename(&staged_version_json, &version_json).map_err(|source| {
                            CoreError::Io {
                                path: version_json,
                                source,
                            }
                            .to_i18n()
                        })?;

                        let target_client_jar = target.client_jar();
                        std::fs::rename(&staged_client_jar, &target_client_jar).map_err(
                            |source| {
                                CoreError::Io {
                                    path: target_client_jar,
                                    source,
                                }
                                .to_i18n()
                            },
                        )?;
                    }

                    let loader_json = target.loader_json();

                    if target.config.mod_loader == ModLoader::Vanilla {
                        remove_file_if_exists(&loader_json)?;
                    } else {
                        std::fs::rename(&staged_loader_json, &loader_json).map_err(|source| {
                            CoreError::Io {
                                path: loader_json,
                                source,
                            }
                            .to_i18n()
                        })?;
                    }

                    version_changed.then_some((metadata, asset_index))
                };

                // Save the config to the latest instance in memory so we don't overwrite other changes made at the same time.
                let updated = {
                    let mut mgr = instance_mgr.write();
                    let inst = mgr.instance_mut(&req.instance_id).ok_or_else(|| {
                        CoreError::InstanceNotFound {
                            id: req.instance_id.clone(),
                        }
                        .to_i18n()
                    })?;
                    // Persist the instance config to disk before updating it in memory.
                    let mut updated = inst.clone();
                    updated.config.game_version = target.config.game_version;
                    updated.config.version_type = target.config.version_type;
                    updated.config.mod_loader = target.config.mod_loader;
                    updated.config.mod_loader_version = target.config.mod_loader_version;
                    updated.save_config().map_err(|e| e.to_i18n())?;
                    inst.config = updated.config.clone();
                    updated
                };

                if let Some((metadata, asset_index)) = runtime_refresh {
                    updated
                        .prepare_runtime(&metadata, asset_index.as_ref(), &env.dirs)
                        .map_err(|e| e.to_i18n())?;
                }

                drop(guard);
                Ok(())
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use craftport_common::fs::TempDirGuard;

    #[test]
    fn test_install_guard_acquire_concurrency_and_cleanup() {
        let temp = TempDirGuard::create_in_temp("guard_lifecycle")
            .expect("failed to create temp test dir");
        let active_install: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

        let inst_a = Instance::new("inst_a", "Inst A", "1.21.1", temp.path())
            .expect("should construct inst_a");
        let inst_b = Instance::new("inst_b", "Inst B", "1.21.1", temp.path())
            .expect("should construct inst_b");

        let guard = InstallGuard::acquire(&active_install, &inst_a)
            .expect("first install guard should succeed");
        assert!(inst_a.dir.exists());
        assert!(inst_a.has_install_mark());
        assert_eq!(active_install.lock().as_deref(), Some("inst_a"));

        // Concurrent install while inst_a is active should fail without clearing inst_a's lock.
        let concurrent = InstallGuard::acquire(&active_install, &inst_b);
        assert!(concurrent.is_err());
        assert!(!inst_b.dir.exists());
        assert_eq!(active_install.lock().as_deref(), Some("inst_a"));

        // Dropping an uncompleted guard removes the marked directory and clears active_install.
        drop(guard);
        assert!(!inst_a.dir.exists());
        assert_eq!(*active_install.lock(), None);
    }

    #[test]
    fn test_install_guard_preserves_existing_dir_and_completed_install() {
        let temp = TempDirGuard::create_in_temp("guard_existing_and_completed")
            .expect("failed to create temp test dir");
        let active_install: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

        let existing = Instance::new("existing", "Existing", "1.21.1", temp.path())
            .expect("should construct existing");
        existing
            .save_config()
            .expect("should save existing instance config");

        // Acquiring over an existing directory fails and leaves the existing directory untouched.
        let err = InstallGuard::acquire(&active_install, &existing);
        assert!(err.is_err());
        assert!(existing.dir.exists());
        assert!(existing.config_file().exists());
        assert_eq!(*active_install.lock(), None);

        // Completed install clears the mark and preserves the instance directory on drop.
        let completed = Instance::new("completed", "Completed", "1.21.1", temp.path())
            .expect("should construct completed");
        let mut guard = InstallGuard::acquire(&active_install, &completed)
            .expect("guard should acquire for new instance");
        completed.save_config().expect("should save config");
        completed
            .clear_installing()
            .expect("should clear install mark");
        guard.completed = true;
        drop(guard);

        assert!(completed.dir.exists());
        assert!(completed.config_file().exists());
        assert!(!completed.has_install_mark());
        assert_eq!(*active_install.lock(), None);
    }

    #[test]
    fn test_modify_guard_acquire_concurrency_and_cleanup() {
        let temp = TempDirGuard::create_in_temp("modify_guard_lifecycle")
            .expect("failed to create temp test dir");
        let active_install: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

        // Non-existent instance directory fails without acquiring active_install
        let missing = Instance::new("missing_inst", "Missing", "1.21.1", temp.path())
            .expect("should construct missing instance");
        assert!(ModifyGuard::acquire(&active_install, &missing).is_err());
        assert_eq!(*active_install.lock(), None);

        // Existing instance with stale staging file succeeds and recreates a clean staging dir
        let inst_a = Instance::new("inst_a", "Inst A", "1.21.1", temp.path())
            .expect("should construct inst_a");
        inst_a.save_config().expect("should save inst_a config");
        let stale_file = inst_a.modify_staging_dir().join("stale.json");
        std::fs::create_dir_all(inst_a.modify_staging_dir()).expect("create stale staging dir");
        std::fs::write(&stale_file, b"{}").expect("write stale file");

        let inst_b = Instance::new("inst_b", "Inst B", "1.21.1", temp.path())
            .expect("should construct inst_b");
        inst_b.save_config().expect("should save inst_b config");

        let guard = ModifyGuard::acquire(&active_install, &inst_a)
            .expect("modify guard should acquire for existing instance");
        assert!(inst_a.modify_staging_dir().exists());
        assert!(!stale_file.exists());
        assert_eq!(active_install.lock().as_deref(), Some("inst_a"));

        // Concurrent acquire on another instance fails without clearing inst_a's lock
        assert!(ModifyGuard::acquire(&active_install, &inst_b).is_err());
        assert!(!inst_b.modify_staging_dir().exists());
        assert_eq!(active_install.lock().as_deref(), Some("inst_a"));

        // Dropping releases active_install and removes staging while preserving instance files
        drop(guard);
        assert!(!inst_a.modify_staging_dir().exists());
        assert!(inst_a.dir.exists());
        assert!(inst_a.config_file().exists());
        assert_eq!(*active_install.lock(), None);

        // If active_install now belongs to a different instance, drop must not clear it
        let guard_b = ModifyGuard::acquire(&active_install, &inst_b)
            .expect("modify guard should acquire for inst_b");
        *active_install.lock() = Some("other_inst".to_string());
        drop(guard_b);
        assert!(!inst_b.modify_staging_dir().exists());
        assert_eq!(active_install.lock().as_deref(), Some("other_inst"));
    }

    #[test]
    fn test_spawn_modify_instance_to_vanilla_and_concurrency() {
        use craftport_core::task::{TaskEvent, TaskState};
        use std::time::Duration;

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("failed to build tokio test runtime");

        rt.block_on(async {
            let temp = TempDirGuard::create_in_temp("spawn_modify_vanilla")
                .expect("failed to create temp test dir");
            let dirs = LauncherDirs::with_paths(
                temp.path().join("config"),
                temp.path().join("data"),
                temp.path().join("cache"),
            );

            let mut inst =
                Instance::new("fabric_inst", "Fabric Inst", "1.21.1", &dirs.versions_dir())
                    .expect("should construct fabric_inst");
            inst.config.mod_loader = ModLoader::Fabric;
            inst.config.mod_loader_version = Some("0.16.10".to_string());
            inst.save_config().expect("should save initial config");
            std::fs::write(inst.loader_json(), b"{}").expect("should write loader.json");

            let mgr = Arc::new(SharedState::<InstanceManager>::new());
            {
                let mut guard = mgr.write();
                guard.versions_dir = dirs.versions_dir();
                guard.config_dir = dirs.config_dir().to_path_buf();
                guard.instances.push(inst.clone());
            }

            let config = Arc::new(SharedState::new());
            let active_install = Arc::new(Mutex::new(None));
            let client = reqwest::Client::builder()
                .no_proxy()
                .build()
                .expect("failed to build test client");
            let tasks = TaskManager::new();
            let mut sub = tasks.subscribe();

            let make_ctx = || InstallContext {
                mgr: Arc::clone(&mgr),
                client: client.clone(),
                bulk_client: client.clone(),
                dirs: dirs.clone(),
                config: Arc::clone(&config),
                active_install: Arc::clone(&active_install),
            };

            async fn wait_for_finish(
                sub: &mut craftport_core::task::TaskSubscription,
            ) -> craftport_core::task::TaskSnapshot {
                tokio::time::timeout(Duration::from_secs(5), async {
                    loop {
                        let ev = sub.next().await.expect("subscription closed unexpectedly");
                        if let TaskEvent::Upsert(snap) = ev
                            && snap.state.is_finished()
                        {
                            return snap;
                        }
                    }
                })
                .await
                .expect("timed out waiting for modify task to finish")
            }

            // 1. Concurrent active_install rejects modification and leaves instance intact
            *active_install.lock() = Some("other_task".to_string());
            spawn_modify_instance(
                &tasks,
                ModifyInstanceRequest {
                    instance_id: "fabric_inst".to_string(),
                    game_version: None,
                    mod_loader: ModLoader::Vanilla,
                    mod_loader_version: None,
                },
                make_ctx(),
            );
            let rejected = wait_for_finish(&mut sub).await;
            assert!(matches!(rejected.state, TaskState::Failed(_)));
            assert!(!rejected.retryable);
            assert!(inst.loader_json().exists());
            assert_eq!(
                mgr.read()
                    .instance("fabric_inst")
                    .expect("instance exists")
                    .config
                    .mod_loader,
                ModLoader::Fabric
            );
            *active_install.lock() = None;

            // 2. Switching Fabric -> Vanilla removes loader.json, cleans staging, updates memory & disk
            spawn_modify_instance(
                &tasks,
                ModifyInstanceRequest {
                    instance_id: "fabric_inst".to_string(),
                    game_version: None,
                    mod_loader: ModLoader::Vanilla,
                    mod_loader_version: Some("should-be-cleared".to_string()),
                },
                make_ctx(),
            );
            let succeeded = wait_for_finish(&mut sub).await;
            assert_eq!(succeeded.state, TaskState::Succeeded);
            assert!(!succeeded.retryable);
            assert!(!inst.loader_json().exists());
            assert!(!inst.modify_staging_dir().exists());
            assert_eq!(*active_install.lock(), None);

            {
                let mgr_read = mgr.read();
                let mem_inst = mgr_read.instance("fabric_inst").expect("instance exists");
                assert_eq!(mem_inst.config.mod_loader, ModLoader::Vanilla);
                assert_eq!(mem_inst.config.mod_loader_version, None);
            }
            let disk_inst =
                Instance::load_from_dir(&inst.dir).expect("should reload instance from disk");
            assert_eq!(disk_inst.config.mod_loader, ModLoader::Vanilla);
            assert_eq!(disk_inst.config.mod_loader_version, None);

            // 3. Switching to Vanilla again when loader.json is already absent succeeds idempotently
            spawn_modify_instance(
                &tasks,
                ModifyInstanceRequest {
                    instance_id: "fabric_inst".to_string(),
                    game_version: None,
                    mod_loader: ModLoader::Vanilla,
                    mod_loader_version: None,
                },
                make_ctx(),
            );
            let idempotent = wait_for_finish(&mut sub).await;
            assert_eq!(idempotent.state, TaskState::Succeeded);
            assert_eq!(*active_install.lock(), None);
        });
    }

    #[test]
    fn test_remove_file_if_exists() {
        let temp = TempDirGuard::create_in_temp("remove_file_if_exists")
            .expect("failed to create temp test dir");
        let file = temp.path().join("sample.json");
        std::fs::write(&file, b"{}").expect("write sample file");

        assert!(remove_file_if_exists(&file).is_ok());
        assert!(!file.exists());

        // Missing file succeeds idempotently
        assert!(remove_file_if_exists(&file).is_ok());

        // Removing a directory fails instead of swallowing non-NotFound errors
        let subdir = temp.path().join("nested_dir");
        std::fs::create_dir_all(&subdir).expect("create subdir");
        assert!(remove_file_if_exists(&subdir).is_err());
        assert!(subdir.exists());
    }

    #[test]
    fn test_spawn_modify_instance_switch_game_version() {
        use craftport_common::hash::sha1_hex;
        use craftport_core::task::{TaskEvent, TaskState};
        use craftport_minecraft::{
            AssetIndexInfo, DownloadFile, Library, LibraryArtifact, LibraryDownloads,
            VersionDownloads, VersionType,
        };
        use std::collections::HashMap;
        use std::time::Duration;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("failed to build tokio test runtime");

        rt.block_on(async {
            let temp = TempDirGuard::create_in_temp("spawn_modify_switch_version")
                .expect("failed to create temp test dir");
            let dirs = LauncherDirs::with_paths(
                temp.path().join("config"),
                temp.path().join("data"),
                temp.path().join("cache"),
            );

            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind mock server");
            let addr = listener.local_addr().expect("get local addr");

            let client_jar_bytes = b"new-client-jar-1.21.4".to_vec();
            let client_jar_sha1 = sha1_hex(&client_jar_bytes);
            let lib_jar_bytes = b"test-library-bytes".to_vec();
            let lib_jar_sha1 = sha1_hex(&lib_jar_bytes);
            let asset_index_bytes = br#"{"objects":{}}"#.to_vec();
            let asset_index_sha1 = sha1_hex(&asset_index_bytes);

            let valid_metadata = VersionMetadata {
                id: "1.21.4".to_string(),
                version_type: VersionType::Snapshot,
                main_class: "net.minecraft.client.main.Main".to_string(),
                minecraft_arguments: None,
                arguments: None,
                assets: Some("17".to_string()),
                asset_index: AssetIndexInfo {
                    id: "17".to_string(),
                    sha1: asset_index_sha1.clone(),
                    size: asset_index_bytes.len() as u64,
                    total_size: 0,
                    url: format!("http://{addr}/assets/17.json"),
                },
                downloads: VersionDownloads {
                    client: DownloadFile {
                        sha1: client_jar_sha1.clone(),
                        size: client_jar_bytes.len() as u64,
                        url: format!("http://{addr}/client-1.21.4.jar"),
                    },
                    server: None,
                },
                java_version: None,
                libraries: vec![Library {
                    name: "com.example:testlib:1.0".to_string(),
                    downloads: Some(LibraryDownloads {
                        artifact: Some(LibraryArtifact {
                            path: Some("com/example/testlib/1.0/testlib-1.0.jar".to_string()),
                            sha1: lib_jar_sha1,
                            size: lib_jar_bytes.len() as u64,
                            url: format!("http://{addr}/libs/testlib-1.0.jar"),
                        }),
                        classifiers: None,
                    }),
                    url: None,
                    sha1: None,
                    size: None,
                    natives: None,
                    rules: None,
                    extract: None,
                }],
            };
            let valid_metadata_bytes =
                serde_json::to_vec(&valid_metadata).expect("serialize valid metadata");
            let valid_metadata_sha1 = sha1_hex(&valid_metadata_bytes);

            let broken_metadata = VersionMetadata {
                id: "1.21.5".to_string(),
                version_type: VersionType::Release,
                main_class: "net.minecraft.client.main.Main".to_string(),
                minecraft_arguments: None,
                arguments: None,
                assets: Some("18".to_string()),
                asset_index: AssetIndexInfo {
                    id: "18".to_string(),
                    sha1: asset_index_sha1,
                    size: 0,
                    total_size: 0,
                    url: format!("http://{addr}/assets/fail.json"),
                },
                downloads: VersionDownloads {
                    client: DownloadFile {
                        sha1: client_jar_sha1,
                        size: client_jar_bytes.len() as u64,
                        url: format!("http://{addr}/client-1.21.4.jar"),
                    },
                    server: None,
                },
                java_version: None,
                libraries: Vec::new(),
            };
            let broken_metadata_bytes =
                serde_json::to_vec(&broken_metadata).expect("serialize broken metadata");
            let broken_metadata_sha1 = sha1_hex(&broken_metadata_bytes);

            let mut routes: HashMap<String, (u16, Vec<u8>)> = HashMap::new();
            routes.insert(
                "/versions/1.21.4.json".to_string(),
                (200, valid_metadata_bytes.clone()),
            );
            routes.insert(
                "/versions/broken.json".to_string(),
                (200, broken_metadata_bytes),
            );
            routes.insert("/assets/17.json".to_string(), (200, asset_index_bytes));
            routes.insert("/assets/fail.json".to_string(), (500, Vec::new()));
            routes.insert(
                "/client-1.21.4.jar".to_string(),
                (200, client_jar_bytes.clone()),
            );
            routes.insert(
                "/libs/testlib-1.0.jar".to_string(),
                (200, lib_jar_bytes.clone()),
            );
            let routes = Arc::new(routes);

            let server_handle = tokio::spawn(async move {
                loop {
                    let Ok((mut stream, _)) = listener.accept().await else {
                        break;
                    };
                    let routes = Arc::clone(&routes);
                    tokio::spawn(async move {
                        let mut raw = Vec::new();
                        let mut buf = [0u8; 1024];
                        loop {
                            let Ok(n) = stream.read(&mut buf).await else {
                                return;
                            };
                            if n == 0 {
                                break;
                            }
                            raw.extend_from_slice(&buf[..n]);
                            if raw.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                        let req_str = String::from_utf8_lossy(&raw);
                        let path = req_str
                            .lines()
                            .next()
                            .and_then(|line| line.split_whitespace().nth(1))
                            .unwrap_or("/");
                        let (status, body) = routes
                            .get(path)
                            .cloned()
                            .unwrap_or_else(|| (404, Vec::new()));
                        let status_line = match status {
                            200 => "200 OK",
                            500 => "500 Internal Server Error",
                            _ => "404 Not Found",
                        };
                        let header = format!(
                            "HTTP/1.1 {status_line}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(header.as_bytes()).await;
                        let _ = stream.write_all(&body).await;
                        let _ = stream.flush().await;
                    });
                }
            });

            // Prepare existing Fabric 1.21.1 instance with existing files and stale native
            let mut inst =
                Instance::new("switch_inst", "Switch Inst", "1.21.1", &dirs.versions_dir())
                    .expect("should construct switch_inst");
            inst.config.version_type = Some(VersionType::Release);
            inst.config.mod_loader = ModLoader::Fabric;
            inst.config.mod_loader_version = Some("0.16.10".to_string());
            inst.save_config().expect("save initial config");
            std::fs::write(inst.version_json(), b"old-version-json").expect("write old json");
            std::fs::write(inst.client_jar(), b"old-client-jar").expect("write old jar");
            std::fs::write(inst.loader_json(), b"old-loader-json").expect("write old loader");
            std::fs::create_dir_all(inst.natives_dir()).expect("create natives dir");
            let stale_native = inst.natives_dir().join("stale_native.so");
            std::fs::write(&stale_native, b"stale").expect("write stale native");

            let mgr = Arc::new(SharedState::<InstanceManager>::new());
            {
                let mut guard = mgr.write();
                guard.versions_dir = dirs.versions_dir();
                guard.config_dir = dirs.config_dir().to_path_buf();
                guard.instances.push(inst.clone());
            }

            let config = Arc::new(SharedState::new());
            let active_install = Arc::new(Mutex::new(None));
            let client = reqwest::Client::builder()
                .no_proxy()
                .build()
                .expect("build test client");
            let tasks = TaskManager::new();
            let mut sub = tasks.subscribe();

            let make_ctx = || InstallContext {
                mgr: Arc::clone(&mgr),
                client: client.clone(),
                bulk_client: client.clone(),
                dirs: dirs.clone(),
                config: Arc::clone(&config),
                active_install: Arc::clone(&active_install),
            };

            async fn wait_for_finish(
                sub: &mut craftport_core::task::TaskSubscription,
            ) -> craftport_core::task::TaskSnapshot {
                tokio::time::timeout(Duration::from_secs(5), async {
                    loop {
                        let ev = sub.next().await.expect("subscription closed unexpectedly");
                        if let TaskEvent::Upsert(snap) = ev
                            && snap.state.is_finished()
                        {
                            return snap;
                        }
                    }
                })
                .await
                .expect("timed out waiting for modify task to finish")
            }

            // 1. Mid-flight failure leaves existing files, config, and natives intact and cleans staging
            spawn_modify_instance(
                &tasks,
                ModifyInstanceRequest {
                    instance_id: "switch_inst".to_string(),
                    game_version: Some(VersionEntry {
                        id: "1.21.5".to_string(),
                        version_type: VersionType::Release,
                        url: format!("http://{addr}/versions/broken.json"),
                        time: String::new(),
                        release_time: String::new(),
                        sha1: broken_metadata_sha1,
                        compliance_level: 1,
                    }),
                    mod_loader: ModLoader::Vanilla,
                    mod_loader_version: None,
                },
                make_ctx(),
            );
            let failed = wait_for_finish(&mut sub).await;
            assert!(matches!(failed.state, TaskState::Failed(_)));
            assert!(!failed.retryable);
            assert_eq!(
                std::fs::read(inst.version_json()).expect("read old version json"),
                b"old-version-json"
            );
            assert_eq!(
                std::fs::read(inst.client_jar()).expect("read old client jar"),
                b"old-client-jar"
            );
            assert_eq!(
                std::fs::read(inst.loader_json()).expect("read old loader json"),
                b"old-loader-json"
            );
            assert!(stale_native.exists());
            assert!(!inst.modify_staging_dir().exists());
            assert_eq!(*active_install.lock(), None);
            {
                let mgr_read = mgr.read();
                let mem_inst = mgr_read.instance("switch_inst").expect("instance exists");
                assert_eq!(mem_inst.config.game_version, "1.21.1");
                assert_eq!(mem_inst.config.version_type, Some(VersionType::Release));
                assert_eq!(mem_inst.config.mod_loader, ModLoader::Fabric);
                assert_eq!(
                    mem_inst.config.mod_loader_version.as_deref(),
                    Some("0.16.10")
                );
            }
            let disk_after_fail =
                Instance::load_from_dir(&inst.dir).expect("reload disk config after fail");
            assert_eq!(disk_after_fail.config.game_version, "1.21.1");
            assert_eq!(disk_after_fail.config.mod_loader, ModLoader::Fabric);

            // 2. Successful switch (1.21.1 Fabric -> 1.21.4 Snapshot Vanilla)
            spawn_modify_instance(
                &tasks,
                ModifyInstanceRequest {
                    instance_id: "switch_inst".to_string(),
                    game_version: Some(VersionEntry {
                        id: "1.21.4".to_string(),
                        version_type: VersionType::Snapshot,
                        url: format!("http://{addr}/versions/1.21.4.json"),
                        time: String::new(),
                        release_time: String::new(),
                        sha1: valid_metadata_sha1,
                        compliance_level: 1,
                    }),
                    mod_loader: ModLoader::Vanilla,
                    mod_loader_version: Some("ignored".to_string()),
                },
                make_ctx(),
            );
            let succeeded = wait_for_finish(&mut sub).await;
            assert_eq!(succeeded.state, TaskState::Succeeded);
            assert!(!succeeded.retryable);
            assert_eq!(succeeded.stages.len(), 4);
            assert_eq!(
                std::fs::read(inst.version_json()).expect("read new version json"),
                valid_metadata_bytes
            );
            assert_eq!(
                std::fs::read(inst.client_jar()).expect("read new client jar"),
                client_jar_bytes
            );
            assert_eq!(
                std::fs::read(
                    dirs.libraries_dir()
                        .join("com/example/testlib/1.0/testlib-1.0.jar")
                )
                .expect("read downloaded library jar"),
                lib_jar_bytes
            );
            assert!(!inst.loader_json().exists());
            assert!(!inst.modify_staging_dir().exists());
            assert!(inst.natives_dir().exists());
            assert!(!stale_native.exists());
            assert_eq!(*active_install.lock(), None);

            {
                let mgr_read = mgr.read();
                let mem_inst = mgr_read.instance("switch_inst").expect("instance exists");
                assert_eq!(mem_inst.config.game_version, "1.21.4");
                assert_eq!(mem_inst.config.version_type, Some(VersionType::Snapshot));
                assert_eq!(mem_inst.config.mod_loader, ModLoader::Vanilla);
                assert_eq!(mem_inst.config.mod_loader_version, None);
            }
            let disk_inst =
                Instance::load_from_dir(&inst.dir).expect("reload disk config after switch");
            assert_eq!(disk_inst.config.game_version, "1.21.4");
            assert_eq!(disk_inst.config.version_type, Some(VersionType::Snapshot));
            assert_eq!(disk_inst.config.mod_loader, ModLoader::Vanilla);
            assert_eq!(disk_inst.config.mod_loader_version, None);

            // 3. Providing game_version matching current version skips version-change pipeline
            spawn_modify_instance(
                &tasks,
                ModifyInstanceRequest {
                    instance_id: "switch_inst".to_string(),
                    game_version: Some(VersionEntry {
                        id: "1.21.4".to_string(),
                        version_type: VersionType::Snapshot,
                        url: "http://127.0.0.1:9/unreachable.json".to_string(),
                        time: String::new(),
                        release_time: String::new(),
                        sha1: String::new(),
                        compliance_level: 1,
                    }),
                    mod_loader: ModLoader::Vanilla,
                    mod_loader_version: None,
                },
                make_ctx(),
            );
            let unchanged = wait_for_finish(&mut sub).await;
            assert_eq!(unchanged.state, TaskState::Succeeded);
            assert_eq!(unchanged.stages.len(), 1);
            assert_eq!(
                std::fs::read(inst.client_jar()).expect("client jar remains intact"),
                client_jar_bytes
            );
            assert_eq!(*active_install.lock(), None);

            server_handle.abort();
        });
    }
}
