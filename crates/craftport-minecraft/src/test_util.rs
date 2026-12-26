// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::{collections::HashMap, fs::File, io::Write, path::Path};

use zip::{ZipWriter, write::SimpleFileOptions};

use crate::{
    AssetIndexInfo, AssetVersion, DownloadFile, Library, LibraryArtifact, LibraryDownloads,
    ManualDownloadReason, ManualModpackFile, ProjectHost, ReleaseType, VersionDownloads,
    VersionMetadata, VersionType,
    curseforge::{FileHash, ModFile, ModInfo},
};

pub fn create_test_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let file = File::create(path).expect("failed to create zip file");
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default();

    for (name, content) in entries {
        if name.ends_with('/') {
            zip.add_directory(*name, options)
                .expect("failed to add directory to zip");
        } else {
            zip.start_file(*name, options)
                .expect("failed to start zip file");
            zip.write_all(content)
                .expect("failed to write zip file content");
        }
    }
    zip.finish().expect("failed to finish zip file");
}

pub fn make_test_metadata(libraries: Vec<Library>) -> VersionMetadata {
    VersionMetadata {
        id: "1.21.1".to_string(),
        version_type: VersionType::Release,
        main_class: "net.minecraft.client.main.Main".to_string(),
        arguments: None,
        minecraft_arguments: None,
        assets: None,
        asset_index: AssetIndexInfo {
            id: "17".to_string(),
            sha1: "abc".to_string(),
            size: 10,
            total_size: 20,
            url: "https://example.com".to_string(),
        },
        downloads: VersionDownloads {
            client: DownloadFile {
                sha1: "sha_client".to_string(),
                size: 1000,
                url: "https://example.com/client.jar".to_string(),
            },
            server: None,
        },
        java_version: None,
        libraries,
    }
}

pub fn make_modern_linux_native(name: &str, path: &str) -> Library {
    Library {
        name: name.to_string(),
        downloads: Some(LibraryDownloads {
            artifact: Some(LibraryArtifact {
                path: Some(path.to_string()),
                sha1: "sha_dummy".to_string(),
                size: 100,
                url: "https://example.com/native.jar".to_string(),
            }),
            classifiers: None,
        }),
        natives: None,
        rules: None,
        extract: None,
        url: None,
        sha1: None,
        size: None,
    }
}

pub fn make_legacy_linux_native(name: &str, path: &str) -> Library {
    let mut natives = HashMap::new();
    natives.insert("linux".to_string(), "natives-linux".to_string());

    let mut classifiers = HashMap::new();
    classifiers.insert(
        "natives-linux".to_string(),
        LibraryArtifact {
            path: Some(path.to_string()),
            sha1: "sha_dummy".to_string(),
            size: 100,
            url: "https://example.com/native.jar".to_string(),
        },
    );

    Library {
        name: name.to_string(),
        downloads: Some(LibraryDownloads {
            artifact: None,
            classifiers: Some(classifiers),
        }),
        natives: Some(natives),
        rules: None,
        extract: None,
        url: None,
        sha1: None,
        size: None,
    }
}

pub fn sample_mod_info(id: u64, class_id: Option<u32>, name: &str) -> ModInfo {
    ModInfo {
        id,
        class_id,
        name: name.to_string(),
        slug: name.to_ascii_lowercase().replace(' ', "-"),
        summary: String::new(),
        download_count: 100,
        logo: None,
        authors: Vec::new(),
        categories: Vec::new(),
        latest_files_indexes: Vec::new(),
        allow_mod_distribution: Some(true),
        links: None,
    }
}

pub fn sample_mod_file(
    id: u64,
    mod_id: u64,
    file_name: &str,
    download_url: Option<&str>,
    sha1: Option<&str>,
) -> ModFile {
    ModFile {
        id,
        mod_id,
        display_name: file_name.to_string(),
        file_name: file_name.to_string(),
        release_type: 1,
        file_date: "2026-01-01T00:00:00Z".to_string(),
        file_length: 4096,
        download_count: 50,
        download_url: download_url.map(str::to_string),
        game_versions: vec!["1.20.1".to_string()],
        hashes: sha1
            .map(|v| {
                vec![
                    FileHash {
                        value: "md5ignored".to_string(),
                        algo: 2,
                    },
                    FileHash {
                        value: v.to_string(),
                        algo: 1,
                    },
                ]
            })
            .unwrap_or_default(),
        dependencies: Vec::new(),
        file_fingerprint: 0,
    }
}

pub fn sample_version(
    id: &str,
    release_type: ReleaseType,
    game_versions: &[&str],
    loaders: &[&str],
) -> AssetVersion {
    AssetVersion {
        host: ProjectHost::Modrinth,
        id: id.to_string(),
        project_id: "proj1".to_string(),
        name: format!("Version {id}"),
        version_number: id.to_string(),
        release_type,
        game_versions: game_versions.iter().map(|s| (*s).to_string()).collect(),
        loaders: loaders.iter().map(|s| (*s).to_string()).collect(),
        date_published: "2026-01-01T00:00:00Z".to_string(),
        downloads: 100,
        primary_file: None,
        dependencies: Vec::new(),
    }
}

pub fn sample_manual_entry(
    project_id: u64,
    file_id: u64,
    file_name: Option<&str>,
    target_dir: &str,
    file_length: Option<u64>,
    sha1: Option<String>,
    md5: Option<String>,
) -> ManualModpackFile {
    ManualModpackFile {
        project_id,
        file_id,
        project_name: Some(format!("Project {project_id}")),
        file_name: file_name.map(str::to_string),
        target_dir: target_dir.to_string(),
        page_url: format!("https://www.curseforge.com/projects/{project_id}/files/{file_id}"),
        required: true,
        reason: ManualDownloadReason::DistributionDisabled,
        file_length,
        sha1,
        md5,
    }
}
