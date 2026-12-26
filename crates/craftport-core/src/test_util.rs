// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::{
    path::{Path, PathBuf},
    time::SystemTime,
};

use craftport_minecraft::{ProjectHost, ReleaseType};

use crate::{
    Instance, LauncherDirs, ModLoader,
    crash::{CrashContext, ExitReason},
    java::{self, JavaInstallation},
    mods::lookup::ModRemoteInfo,
};

pub fn mock_dirs_in(base: &Path) -> LauncherDirs {
    LauncherDirs::with_paths(base.join("config"), base.join("data"), base.join("cache"))
}

pub fn mock_dirs() -> LauncherDirs {
    mock_dirs_in(Path::new("/mock"))
}

pub fn mock_java_entry(
    path: impl Into<PathBuf>,
    major: u32,
    version: &str,
    source: java::JavaSource,
) -> JavaInstallation {
    JavaInstallation {
        path: path.into(),
        info: crate::java::JavaInfo {
            version: version.to_string(),
            major_version: major,
            vendor: Some("MockVendor".to_string()),
            is_64bit: true,
            arch: None,
        },
        source,
    }
}

pub fn make_test_instance(
    id: &str,
    name: &str,
    game_version: &str,
    versions_dir: &Path,
) -> Instance {
    Instance::new(id, name, game_version, versions_dir).expect("should create test instance")
}

pub fn save_test_instance(
    id: &str,
    name: &str,
    game_version: &str,
    versions_dir: &Path,
) -> Instance {
    let instance = make_test_instance(id, name, game_version, versions_dir);
    instance
        .save_config()
        .expect("should save test instance config");
    instance
}

pub fn sample_mod_remote_info(host: ProjectHost, project_id: &str, title: &str) -> ModRemoteInfo {
    ModRemoteInfo {
        host,
        project_id: project_id.to_string(),
        version_id: format!("ver-{project_id}"),
        title: title.to_string(),
        description: Some(format!("Description for {title}")),
        version_number: Some("1.0.0".to_string()),
        icon_url: Some("https://example.com/icon.png".to_string()),
        website_url: Some(format!("https://example.com/{project_id}")),
        release_type: ReleaseType::Release,
        date_published: "0".to_string(),
        sha1: "13123".to_string(),
    }
}

pub fn mock_crash_context(
    game_dir: PathBuf,
    launcher_logs_dir: PathBuf,
    spawn_time: SystemTime,
) -> CrashContext {
    CrashContext {
        instance_id: "fabric-1-21".to_string(),
        instance_name: "Fabric 1.21".to_string(),
        game_version: "1.21.1".to_string(),
        mod_loader: ModLoader::Fabric,
        mod_loader_version: Some("0.16.5".to_string()),
        game_dir,
        launcher_logs_dir,
        spawn_time,
        pid: Some(4242),
        java_version: "21.0.4".to_string(),
        max_memory_mb: 4096,
        exit_reason: ExitReason::Code(1),
    }
}
