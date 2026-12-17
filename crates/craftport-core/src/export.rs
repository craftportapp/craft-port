// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use craftport_common::fs::is_safe_filename;
use craftport_minecraft::MinecraftError;
use craftport_minecraft::ModpackLoader;
use craftport_minecraft::modpack::normalize_relative_path;
use craftport_minecraft::modrinth::FileHashes;
use craftport_minecraft::modrinth::MODRINTH_API_BASE_URL;
use craftport_minecraft::mrpack::MrpackFile;
use tracing::warn;
use walkdir::WalkDir;

use crate::CoreError;
use crate::Instance;
use crate::ModLoader;
use crate::Result;

const HARD_EXCLUDED_FILES: &[&str] = &[
    "craftport.toml",
    "loader.json",
    ".abnormal",
    crate::instance::INSTALL_MARK,
    crate::manual::MANUAL_DOWNLOADS_FILE,
];

/// Check the whitelist by default instead of the blacklist to avoid including junk files.
/// Assume users of this feature aren't beginners, as novices generally won't use it anyway.
const DEFAULT_SELECTED_DIRS: &[&str] = &[
    "mods",
    "config",
    "defaultconfigs",
    "resourcepacks",
    "shaderpacks",
    "kubejs",
    "scripts",
];

const NATIVES_DIR_PREFIX: &str = "natives-";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: Option<u64>,
    pub default_selected: bool,
}

fn is_hard_excluded_dir(name: &str) -> bool {
    name.starts_with(NATIVES_DIR_PREFIX)
}

fn is_hard_excluded_file(name: &str, client_jar: &str, version_json: &str) -> bool {
    HARD_EXCLUDED_FILES.contains(&name) || name == client_jar || name == version_json
}

pub fn scan_instance_files(instance: &Instance) -> Result<Vec<ExportEntry>> {
    let root = instance.game_dir();
    if !root.exists() {
        return Ok(Vec::new());
    }

    let client_jar = format!("{}.jar", instance.id());
    let version_json = format!("{}.json", instance.id());

    let mut entries = Vec::new();

    for entry in fs::read_dir(root).map_err(|source| CoreError::Io {
        path: root.to_path_buf(),
        source,
    })? {
        let entry = entry.map_err(|source| CoreError::Io {
            path: root.to_path_buf(),
            source,
        })?;
        let path = entry.path();

        // `DirEntry::file_type` does not follow symlinks.
        let file_type = entry.file_type().map_err(|source| CoreError::Io {
            path: path.clone(),
            source,
        })?;
        if file_type.is_symlink() {
            continue;
        }

        let Ok(name) = entry.file_name().into_string() else {
            warn!("Skipping non-UTF-8 entry: {}", path.display());
            continue;
        };

        if file_type.is_dir() {
            if is_hard_excluded_dir(&name) {
                // No need for natives dir
                continue;
            }
            let default_selected = DEFAULT_SELECTED_DIRS.contains(&name.as_str());
            entries.push(ExportEntry {
                name,
                is_dir: true,
                size: None,
                default_selected,
            });
        } else if file_type.is_file() {
            if is_hard_excluded_file(&name, &client_jar, &version_json) {
                continue;
            }
            let size = entry
                .metadata()
                .map_err(|source| CoreError::Io { path, source })?
                .len();

            entries.push(ExportEntry {
                name,
                is_dir: false,
                size: Some(size),
                default_selected: false, // Generally, files in the instance root directory don't need to be checked by default.
            });
        }
    }

    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
    Ok(entries)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CollectedFiles {
    pub mods: Vec<(String, PathBuf)>,
    pub overrides: Vec<(String, PathBuf)>,
}

pub fn collect_export_files(instance: &Instance, selected: &[String]) -> Result<CollectedFiles> {
    let root = instance.game_dir();
    let client_jar = format!("{}.jar", instance.id());
    let version_json = format!("{}.json", instance.id());

    let mut seen = HashSet::with_capacity(selected.len());
    let mut mods = Vec::new();
    let mut overrides = Vec::new();

    for name in selected {
        if !seen.insert(name.as_str()) {
            continue;
        }
        if !is_safe_filename(name) {
            return Err(CoreError::InvalidFileName { name: name.clone() });
        }

        let abs = root.join(name);
        let meta = match fs::symlink_metadata(&abs) {
            Ok(meta) => meta,
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(source) => return Err(CoreError::Io { path: abs, source }),
        };
        if meta.file_type().is_symlink() {
            continue;
        }

        if meta.is_file() {
            if is_hard_excluded_file(name, &client_jar, &version_json) {
                continue;
            }
            let rel_path = normalize_relative_path(name)?;
            overrides.push((rel_path, abs));
            continue;
        }
        if !meta.is_dir() || is_hard_excluded_dir(name) {
            continue;
        }

        let is_mods_dir = name == "mods";
        let walker = WalkDir::new(&abs)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| e.depth() == 0 || !e.path_is_symlink());

        for item in walker {
            let entry = match item {
                Ok(entry) => entry,
                Err(err) => {
                    let path = err.path().unwrap_or(&abs).to_path_buf();
                    if let Some(source) = err.into_io_error() {
                        return Err(CoreError::Io { path, source });
                    }
                    continue;
                }
            };

            if !entry.file_type().is_file() {
                continue;
            }

            let Ok(rel) = entry.path().strip_prefix(root) else {
                continue;
            };

            let Some(raw_rel) = rel.to_str() else {
                warn!("Skipping non-UTF-8 path: {}", entry.path().display());
                continue;
            };

            if is_mods_dir {
                let lower_name = entry.file_name().to_str().map(str::to_ascii_lowercase);
                if lower_name
                    .as_deref()
                    .is_some_and(|n| n.ends_with(".jar.disabled"))
                {
                    continue;
                }
                let rel_path = normalize_relative_path(raw_rel)?;
                // Only collect non-disabled mods in the mods folder layer
                if entry.depth() == 1 && lower_name.as_deref().is_some_and(|n| n.ends_with(".jar"))
                {
                    mods.push((rel_path, entry.into_path()));
                } else {
                    // All other content will be put into overrides
                    overrides.push((rel_path, entry.into_path()));
                }
            } else {
                let rel_path = normalize_relative_path(raw_rel)?;
                overrides.push((rel_path, entry.into_path()));
            }
        }
    }

    mods.sort_by(|(a, _), (b, _)| a.cmp(b));
    overrides.sort_by(|(a, _), (b, _)| a.cmp(b));

    Ok(CollectedFiles { mods, overrides })
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolvedMods {
    pub indexed: Vec<MrpackFile>,
    pub fallback_overrides: Vec<(String, PathBuf)>,
}

struct HashedMod {
    rel_path: String,
    abs_path: PathBuf,
    sha1: String,
    size: u64,
}

async fn resolve_export_mods_with_base_url(
    client: &reqwest::Client,
    mods: Vec<(String, PathBuf)>,
    base_url: &str,
) -> Result<ResolvedMods> {
    if mods.is_empty() {
        return Ok(ResolvedMods::default());
    }

    let hashed = tokio::task::spawn_blocking(move || -> Result<Vec<HashedMod>> {
        let mut out = Vec::with_capacity(mods.len());
        for (rel_path, abs_path) in mods {
            let size = fs::metadata(&abs_path)
                .map_err(|source| CoreError::Io {
                    path: abs_path.clone(),
                    source,
                })?
                .len();
            let sha1 =
                craftport_common::hash::sha1_file(&abs_path).map_err(|source| CoreError::Io {
                    path: abs_path.clone(),
                    source,
                })?;

            out.push(HashedMod {
                rel_path,
                abs_path,
                sha1,
                size,
            });
        }
        Ok(out)
    })
    .await
    .map_err(|err| CoreError::Io {
        path: PathBuf::new(),
        source: std::io::Error::other(err),
    })??;

    let hashes: Vec<String> = hashed.iter().map(|item| item.sha1.clone()).collect();
    let versions = craftport_minecraft::modrinth::fetch_versions_by_sha1_with_base_url(
        client, &hashes, base_url,
    )
    .await?;

    let mut indexed = Vec::new();
    let mut fallback_overrides = Vec::new();

    for item in hashed {
        // Must match strictly
        let matched = versions.get(&item.sha1).and_then(|version| {
            version.files.iter().find(|file| {
                file.hashes
                    .sha1
                    .as_deref()
                    .is_some_and(|h| h.eq_ignore_ascii_case(&item.sha1))
            })
        });

        if let Some(file) = matched
            && file.size == item.size
            && !file.url.trim().is_empty()
            && let Some(sha512) = file
                .hashes
                .sha512
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            // Only put the mods that strictly match successfully
            indexed.push(MrpackFile {
                path: item.rel_path,
                hashes: FileHashes {
                    sha1: Some(item.sha1),
                    sha512: Some(sha512.to_string()),
                },
                env: None,
                downloads: vec![file.url.trim().to_string()],
                file_size: item.size,
            });
        } else {
            fallback_overrides.push((item.rel_path, item.abs_path));
        }
    }

    Ok(ResolvedMods {
        indexed,
        fallback_overrides,
    })
}

pub async fn resolve_export_mods(
    client: &reqwest::Client,
    mods: Vec<(String, PathBuf)>,
) -> Result<ResolvedMods> {
    resolve_export_mods_with_base_url(client, mods, MODRINTH_API_BASE_URL).await
}

pub fn modpack_loader(instance: &Instance) -> Result<Option<ModpackLoader>> {
    let key = match instance.config.mod_loader {
        ModLoader::Vanilla => return Ok(None),
        ModLoader::Fabric => "fabric-loader",
        ModLoader::Quilt => "quilt-loader",
        ModLoader::Forge => "forge",
        ModLoader::NeoForge => "neoforge",
    };

    let version = instance
        .config
        .mod_loader_version
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| MinecraftError::ModpackEmptyDependencyVersion {
            dependency: key.to_string(),
        })?
        .to_string();

    let loader = match instance.config.mod_loader {
        ModLoader::Vanilla => return Ok(None),
        ModLoader::Fabric => ModpackLoader::Fabric(version),
        ModLoader::Quilt => ModpackLoader::Quilt(version),
        ModLoader::Forge => ModpackLoader::Forge(version),
        ModLoader::NeoForge => ModpackLoader::NeoForge(version),
    };

    Ok(Some(loader))
}
