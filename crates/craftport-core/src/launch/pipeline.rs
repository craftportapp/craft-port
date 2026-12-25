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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::java::{JavaInfo, JavaSource};
    use craftport_common::arch::Arch;
    use craftport_common::fs::TempDirGuard;
    use craftport_common::language::Language;
    use craftport_minecraft::{
        AssetIndexInfo, AssetObject, DownloadFile, Library, LibraryArtifact, LibraryDownloads,
        VersionDownloads, VersionType,
    };
    use std::collections::HashMap;
    use std::fs;
    use std::path::PathBuf;

    fn test_http_client() -> reqwest::Client {
        reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("failed to build test HTTP client")
    }

    fn test_metadata(libraries: Vec<Library>) -> VersionMetadata {
        VersionMetadata {
            id: "1.21.4".to_string(),
            version_type: VersionType::Release,
            main_class: "net.minecraft.client.main.Main".to_string(),
            minecraft_arguments: None,
            arguments: None,
            assets: Some("19".to_string()),
            asset_index: AssetIndexInfo {
                id: "19".to_string(),
                sha1: "abc123".to_string(),
                size: 100,
                total_size: 200,
                url: "https://example.com/19.json".to_string(),
            },
            downloads: VersionDownloads {
                client: DownloadFile {
                    sha1: "client_sha1".to_string(),
                    size: 1000,
                    url: "https://example.com/client.jar".to_string(),
                },
                server: None,
            },
            java_version: None,
            libraries,
        }
    }

    fn linux_native_library(name: &str, path: &str) -> Library {
        Library {
            name: name.to_string(),
            downloads: Some(LibraryDownloads {
                artifact: Some(LibraryArtifact {
                    path: Some(path.to_string()),
                    sha1: "dummy_sha1".to_string(),
                    size: 128,
                    url: format!("https://example.com/{path}"),
                }),
                classifiers: None,
            }),
            url: None,
            sha1: None,
            size: None,
            natives: None,
            rules: None,
            extract: None,
        }
    }

    fn test_java(arch: Option<Arch>) -> JavaInstallation {
        JavaInstallation {
            path: PathBuf::from("/mock/java/bin/java"),
            info: JavaInfo {
                version: "21.0.2".to_string(),
                major_version: 21,
                vendor: Some("Adoptium".to_string()),
                is_64bit: true,
                arch,
            },
            source: JavaSource::Discovered,
        }
    }

    #[test]
    fn test_asset_sync_plan_total_bytes_and_saturation() {
        let empty = AssetSyncPlan {
            asset_index: None,
            pending_tasks: Vec::new(),
        };
        assert!(empty.is_empty());
        assert_eq!(empty.total_bytes(), 0);

        let task = |size| DownloadTask {
            name: "item".to_string(),
            url: "https://example.com/item".to_string(),
            destination: PathBuf::from("/mock/item"),
            sha1: String::new(),
            size,
        };

        let normal = AssetSyncPlan {
            asset_index: None,
            pending_tasks: vec![task(100), task(250), task(50)],
        };
        assert!(!normal.is_empty());
        assert_eq!(normal.total_bytes(), 400);

        // Overflowing task sizes must saturate rather than wrap or panic.
        let saturated = AssetSyncPlan {
            asset_index: None,
            pending_tasks: vec![task(u64::MAX), task(1)],
        };
        assert_eq!(saturated.total_bytes(), u64::MAX);
    }

    #[tokio::test]
    async fn test_load_version_metadata_skip_integrity_check_reads_local_only() {
        let temp = TempDirGuard::create_in_temp("pipeline_load_metadata")
            .expect("failed to create temp test dir");
        let dirs = LauncherDirs::with_paths(
            temp.path().join("config"),
            temp.path().join("data"),
            temp.path().join("cache"),
        );
        let mut instance = Instance::new("inst-1", "Inst 1", "1.21.4", &dirs.versions_dir())
            .expect("instance should construct");
        instance.config.skip_integrity_check = true;
        fs::create_dir_all(&instance.dir).expect("create instance dir");

        let client = test_http_client();

        // Missing local version json should return an error.
        assert!(
            load_version_metadata(&instance, &client, &dirs, DownloadSource::Official)
                .await
                .is_err()
        );

        let metadata = test_metadata(Vec::new());
        let json = serde_json::to_string(&metadata).expect("serialize metadata");
        fs::write(instance.version_json(), json).expect("write version json");

        let loaded = load_version_metadata(&instance, &client, &dirs, DownloadSource::Official)
            .await
            .expect("should load local version metadata");
        assert_eq!(loaded.id, "1.21.4");
        assert_eq!(loaded.main_class, "net.minecraft.client.main.Main");
    }

    #[test]
    fn test_apply_java_native_patch_none_and_aarch64() {
        let lwjgl_lib = linux_native_library(
            "org.lwjgl:lwjgl:3.3.1:natives-linux",
            "org/lwjgl/lwjgl/3.3.1/lwjgl-3.3.1-natives-linux.jar",
        );

        // Unknown architecture leaves metadata untouched.
        let mut untouched = test_metadata(vec![lwjgl_lib.clone()]);
        apply_java_native_patch(&mut untouched, &test_java(None))
            .expect("unknown arch should succeed as no-op");
        assert_eq!(
            untouched.libraries[0].name,
            "org.lwjgl:lwjgl:3.3.1:natives-linux"
        );

        // Aarch64 applies the built-in Linux ARM64 native patch table.
        let mut patched = test_metadata(vec![lwjgl_lib]);
        apply_java_native_patch(&mut patched, &test_java(Some(Arch::Aarch64)))
            .expect("aarch64 patch should succeed");
        assert!(
            patched
                .libraries
                .iter()
                .any(|lib| lib.name.contains("arm64") || lib.name.contains("3.3.2")),
            "expected ARM64 native patch to update LWJGL 3.3.1 library, got: {:?}",
            patched.libraries
        );
    }

    #[tokio::test]
    async fn test_plan_asset_sync_skip_integrity_check_local_and_missing() {
        let temp = TempDirGuard::create_in_temp("pipeline_plan_asset_sync")
            .expect("failed to create temp test dir");
        let dirs = LauncherDirs::with_paths(
            temp.path().join("config"),
            temp.path().join("data"),
            temp.path().join("cache"),
        );
        let mut instance = Instance::new("inst-assets", "Assets", "1.21.4", &dirs.versions_dir())
            .expect("instance should construct");
        instance.config.skip_integrity_check = true;

        let metadata = test_metadata(Vec::new());
        let client = test_http_client();

        // Missing local asset index falls back gracefully to None with no pending tasks.
        let missing_plan = plan_asset_sync(
            &instance,
            &metadata,
            &client,
            &dirs,
            DownloadSource::Official,
        )
        .await
        .expect("missing local asset index should not error when skipping integrity check");
        assert!(missing_plan.asset_index.is_none());
        assert!(missing_plan.is_empty());

        // Present local asset index is loaded with no pending tasks.
        let indexes_dir = dirs.assets_dir().join("indexes");
        fs::create_dir_all(&indexes_dir).expect("create indexes dir");
        let mut objects = HashMap::new();
        objects.insert(
            "minecraft/lang/zh_cn.json".to_string(),
            AssetObject {
                hash: "0123456789abcdef0123456789abcdef01234567".to_string(),
                size: 42,
            },
        );
        let index = AssetIndex {
            objects,
            map_to_resources: false,
            is_virtual: false,
        };
        fs::write(
            indexes_dir.join("19.json"),
            serde_json::to_string(&index).expect("serialize asset index"),
        )
        .expect("write asset index");

        let loaded_plan = plan_asset_sync(
            &instance,
            &metadata,
            &client,
            &dirs,
            DownloadSource::Official,
        )
        .await
        .expect("should load local asset index");
        assert_eq!(loaded_plan.asset_index, Some(index));
        assert!(loaded_plan.is_empty());
    }

    #[test]
    fn test_prepare_runtime_sync_language_and_freetype_warning() {
        let temp = TempDirGuard::create_in_temp("pipeline_prepare_runtime")
            .expect("failed to create temp test dir");
        let dirs = LauncherDirs::with_paths(
            temp.path().join("config"),
            temp.path().join("data"),
            temp.path().join("cache"),
        );

        let mut objects = HashMap::new();
        objects.insert(
            "minecraft/lang/zh_cn.json".to_string(),
            AssetObject {
                hash: "0123456789abcdef0123456789abcdef01234567".to_string(),
                size: 42,
            },
        );
        let asset_index = AssetIndex {
            objects,
            map_to_resources: false,
            is_virtual: false,
        };

        let native_rel_path =
            "org/lwjgl/lwjgl-freetype/3.3.3/lwjgl-freetype-3.3.3-natives-linux.jar";
        let native_jar_path = dirs.libraries_dir().join(native_rel_path);
        fs::create_dir_all(
            native_jar_path
                .parent()
                .expect("native jar should have parent dir"),
        )
        .expect("create native library parent dir");
        {
            let file = fs::File::create(&native_jar_path).expect("create native jar");
            let mut zip = zip::ZipWriter::new(file);
            zip.start_file("libfreetype.so", zip::write::SimpleFileOptions::default())
                .expect("start zip entry");
            std::io::Write::write_all(&mut zip, b"dummy native").expect("write zip entry");
            zip.finish().expect("finish native jar");
        }

        let vulnerable_meta = test_metadata(vec![linux_native_library(
            "org.lwjgl:lwjgl-freetype:3.3.3:natives-linux",
            native_rel_path,
        )]);

        let global_config = LauncherConfig {
            language: Language::SimplifiedChinese,
            auto_game_language: true,
            use_system_native_libs: false,
            ..Default::default()
        };

        // 1. Auto language writes options.txt and unpatched FreeType produces a warning.
        let inst_warn = Instance::new("inst-warn", "Warn", "1.21.4", &dirs.versions_dir())
            .expect("instance should construct");
        let warnings = prepare_runtime_sync(
            &inst_warn,
            &global_config,
            &dirs,
            &vulnerable_meta,
            Some(&asset_index),
            true,
        )
        .expect("prepare_runtime_sync should succeed");
        assert_eq!(
            warnings,
            vec![LaunchWarning::VulnerableFreeType {
                version: "3.3.3".to_string(),
            }]
        );
        let options_txt = fs::read_to_string(inst_warn.game_dir().join("options.txt"))
            .expect("options.txt should be created");
        assert_eq!(options_txt, "lang:zh_cn\n");
        assert!(
            inst_warn.natives_dir().join("libfreetype.so").exists(),
            "native library should be extracted into natives dir"
        );

        // 2. Per-instance custom_settings can disable auto_game_language, and
        //    disable_default_lwjgl suppresses the FreeType warning.
        let mut inst_override =
            Instance::new("inst-override", "Override", "1.21.4", &dirs.versions_dir())
                .expect("instance should construct");
        inst_override.config.custom_settings = true;
        inst_override.config.auto_game_language = Some(false);
        inst_override.config.disable_default_lwjgl = true;

        let warnings = prepare_runtime_sync(
            &inst_override,
            &global_config,
            &dirs,
            &vulnerable_meta,
            Some(&asset_index),
            true,
        )
        .expect("prepare_runtime_sync with overrides should succeed");
        assert!(warnings.is_empty());
        assert!(!inst_override.game_dir().join("options.txt").exists());
    }
}
