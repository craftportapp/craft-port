// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use craftport_common::fs::is_safe_filename;
use craftport_minecraft::download::{DownloadTask, download_file_with_progress};
use craftport_minecraft::{
    AssetFile, DownloadSource, ProjectHost, ReleaseType, curseforge, modrinth,
};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tracing::warn;

use crate::mods::ModEntry;
use crate::mods::lookup::ModRemoteInfo;
use crate::{CoreError, ModLoader, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModUpdateDownload {
    Direct(AssetFile),
    // Have fun choking on your precious ad revenue, CurseForge.
    Manual { page_url: String, filename: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModUpdate {
    pub entry: ModEntry,
    pub host: ProjectHost,
    pub project_id: String,
    pub title: String,
    pub current_version: String,
    pub latest_version: String,
    pub latest_release_type: ReleaseType,
    pub download: ModUpdateDownload,
}

fn update_loaders(mod_loader: ModLoader) -> &'static [&'static str] {
    match mod_loader {
        ModLoader::Vanilla => &[],
        ModLoader::Fabric => &["fabric"],
        ModLoader::Quilt => &["quilt", "fabric"],
        ModLoader::Forge => &["forge"],
        ModLoader::NeoForge => &["neoforge"],
    }
}

const ISO_SECOND_LEN: usize = 19;

fn date_to_second(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    let prefix = trimmed.get(..ISO_SECOND_LEN)?;
    prefix.is_ascii().then_some(prefix)
}

fn is_newer_date(candidate: &str, current: &str) -> bool {
    let Some(cand_sec) = date_to_second(candidate) else {
        return false;
    };
    let Some(curr_sec) = date_to_second(current) else {
        // If the time in the local cache is missing, let it go (rely on version_id != current to find out)
        return true;
    };
    cand_sec > curr_sec
}

fn modrinth_version_to_update(
    entry: &ModEntry,
    info: &ModRemoteInfo,
    version: &modrinth::ProjectVersion,
) -> Option<ModUpdate> {
    let file = version.primary_file()?;
    if !is_safe_filename(&file.filename) || !file.filename.to_ascii_lowercase().ends_with(".jar") {
        return None;
    }

    let latest_version = if !version.version_number.trim().is_empty() {
        version.version_number.clone()
    } else {
        version.name.clone()
    };

    Some(ModUpdate {
        entry: entry.clone(),
        host: ProjectHost::Modrinth,
        project_id: info.project_id.clone(),
        title: info.title.clone(),
        current_version: info
            .version_number
            .clone()
            .unwrap_or_else(|| entry.display_name.clone()),
        latest_version,
        latest_release_type: version.version_type,
        download: ModUpdateDownload::Direct(AssetFile {
            url: file.url.clone(),
            filename: file.filename.clone(),
            size: file.size,
            sha1: file.hashes.sha1.clone(),
            sha512: file.hashes.sha512.clone(),
        }),
    })
}

async fn check_modrinth_updates(
    client: &reqwest::Client,
    items: &[(&ModEntry, &ModRemoteInfo)],
    loaders: &[&str],
    game_version: &str,
    cache_dir: &Path,
    download_source: DownloadSource,
) -> Result<HashMap<String, ModUpdate>> {
    if items.is_empty() {
        return Ok(HashMap::new());
    }

    let hashes: Vec<String> = items.iter().map(|(_, info)| info.sha1.clone()).collect();

    let latest = modrinth::fetch_latest_versions(client, &hashes, loaders, &[game_version]).await?;

    let mut updates = HashMap::new();
    let mut fallback = Vec::new();

    for &(entry, info) in items {
        let Some(candidate) = latest.get(&info.sha1.to_ascii_lowercase()) else {
            continue;
        };

        if candidate.id == info.version_id {
            continue;
        }

        if info.release_type.allow_update_to(candidate.version_type) {
            if is_newer_date(&candidate.date_published, &info.date_published)
                && let Some(update) = modrinth_version_to_update(entry, info, candidate)
            {
                updates.insert(entry.jar_name.clone(), update);
            }
        } else {
            fallback.push((entry, info));
        }
    }

    // Handle mods that are not compatible with the channel.
    for (entry, info) in fallback {
        let versions = match modrinth::ProjectVersion::fetch_list_with_cache(
            client,
            &info.project_id,
            loaders,
            &[game_version],
            cache_dir,
            download_source,
            true,
        )
        .await
        {
            Ok(versions) => versions,
            Err(err) => {
                warn!(
                    "Failed to fetch fallback Modrinth versions for '{}': {err}",
                    info.title
                );
                continue;
            }
        };

        let best = versions
            .iter()
            .filter(|v| v.id != info.version_id)
            .filter(|v| info.release_type.allow_update_to(v.version_type))
            .filter(|v| is_newer_date(&v.date_published, &info.date_published))
            .max_by_key(|v| date_to_second(&v.date_published).unwrap_or(""));

        if let Some(best) = best
            && let Some(update) = modrinth_version_to_update(entry, info, best)
        {
            updates.insert(entry.jar_name.clone(), update);
        }
    }

    Ok(updates)
}

fn curseforge_file_to_update(
    entry: &ModEntry,
    info: &ModRemoteInfo,
    mod_id: u64,
    file: &curseforge::ModFile,
) -> Option<ModUpdate> {
    if !is_safe_filename(&file.file_name) || !file.file_name.to_ascii_lowercase().ends_with(".jar")
    {
        return None;
    }

    let latest_version = if !file.display_name.trim().is_empty() {
        file.display_name.clone()
    } else {
        file.file_name.clone()
    };

    let download = match file
        .download_url
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
    {
        Some(url) => ModUpdateDownload::Direct(AssetFile {
            url: url.to_string(),
            filename: file.file_name.clone(),
            size: file.file_length,
            sha1: file.sha1(),
            sha512: None,
        }),
        None => {
            let base = info
                .website_url
                .as_deref()
                .map(|u| u.trim().trim_end_matches('/'))
                .filter(|u| !u.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("https://www.curseforge.com/projects/{mod_id}"));
            ModUpdateDownload::Manual {
                page_url: format!("{base}/files/{}", file.id),
                filename: file.file_name.clone(),
            }
        }
    };

    Some(ModUpdate {
        entry: entry.clone(),
        host: ProjectHost::CurseForge,
        project_id: info.project_id.clone(),
        title: info.title.clone(),
        current_version: info
            .version_number
            .clone()
            .unwrap_or_else(|| entry.display_name.clone()),
        latest_version,
        latest_release_type: ReleaseType::from_cf(file.release_type),
        download,
    })
}

async fn check_curseforge_updates(
    client: &reqwest::Client,
    items: &[(&ModEntry, &ModRemoteInfo)],
    loaders: &[&str],
    game_version: &str,
) -> Result<HashMap<String, ModUpdate>> {
    if items.is_empty() || curseforge::api_key().is_none() {
        return Ok(HashMap::new());
    }

    let targets: Vec<_> = items
        .iter()
        .filter_map(|&(entry, info)| {
            let mod_id = curseforge::parse_project_id(&info.project_id).ok()?;
            let current_file_id = info.version_id.trim().parse::<u64>().ok()?;
            Some((entry, info, mod_id, current_file_id))
        })
        .collect();

    if targets.is_empty() {
        return Ok(HashMap::new());
    }

    let mod_ids: Vec<u64> = targets.iter().map(|(_, _, id, _)| *id).collect();
    let latest =
        curseforge::fetch_latest_versions(client, &mod_ids, loaders, &[game_version]).await?;

    let mut updates = HashMap::new();

    for (entry, info, mod_id, current_file_id) in targets {
        let Some(files) = latest.get(&mod_id) else {
            continue;
        };

        let best = files
            .iter()
            .filter(|f| f.id > current_file_id)
            .filter(|f| {
                info.release_type
                    .allow_update_to(ReleaseType::from_cf(f.release_type))
            })
            .filter(|f| is_newer_date(&f.file_date, &info.date_published))
            .max_by_key(|f| f.id);

        if let Some(best) = best
            && let Some(update) = curseforge_file_to_update(entry, info, mod_id, best)
        {
            updates.insert(entry.jar_name.clone(), update);
        }
    }

    Ok(updates)
}

/// Check whether the mod has a new version and return the key as the name of the jar (remove the .disable one)
pub async fn check_mod_updates(
    client: &reqwest::Client,
    entries: &[ModEntry],
    remote_info: &HashMap<String, ModRemoteInfo>,
    game_version: &str,
    mod_loader: ModLoader,
    cache_dir: &Path,
    download_source: DownloadSource,
) -> Result<HashMap<String, ModUpdate>> {
    if update_loaders(mod_loader).is_empty() || entries.is_empty() || game_version.trim().is_empty()
    {
        return Ok(HashMap::new());
    }

    let mut modrinth_items: Vec<(&ModEntry, &ModRemoteInfo)> = Vec::new();
    let mut cf_items: Vec<(&ModEntry, &ModRemoteInfo)> = Vec::new();

    for entry in entries {
        let Some(info) = remote_info.get(&entry.jar_name) else {
            continue;
        };

        match info.host {
            ProjectHost::CurseForge => cf_items.push((entry, info)),
            ProjectHost::Modrinth => modrinth_items.push((entry, info)),
        }
    }

    let loaders = update_loaders(mod_loader);
    let game_version = game_version.trim();
    let has_mr = !modrinth_items.is_empty();
    let has_cf = !cf_items.is_empty();

    let (mr_res, cf_res) = tokio::join!(
        check_modrinth_updates(
            client,
            &modrinth_items,
            loaders,
            game_version,
            cache_dir,
            download_source,
        ),
        check_curseforge_updates(client, &cf_items, loaders, game_version),
    );

    match (mr_res, cf_res) {
        (Ok(mut mr), Ok(cf)) => {
            mr.extend(cf);
            Ok(mr)
        }
        (Ok(mr), Err(err)) if has_mr => {
            warn!("CurseForge mod update check failed: {err}");
            Ok(mr)
        }
        (Err(err), Ok(cf)) if has_cf => {
            warn!("Modrinth mod update check failed: {err}");
            Ok(cf)
        }
        (Err(err), _) | (_, Err(err)) => Err(err),
    }
}

pub async fn apply_mod_update<F>(
    client: &reqwest::Client,
    mods_dir: &Path,
    entry: &ModEntry,
    file: &AssetFile,
    download_source: DownloadSource,
    on_progress: F,
) -> Result<ModEntry>
where
    F: FnMut(u64, u64),
{
    let Some(old_parsed) = super::ModName::parse(&entry.file_name) else {
        return Err(CoreError::InvalidFileName {
            name: entry.file_name.clone(),
        });
    };

    let Some(new_parsed) = super::ModName::parse(&file.filename).filter(|p| p.enabled) else {
        return Err(CoreError::InvalidFileName {
            name: file.filename.clone(),
        });
    };

    let old_path = mods_dir.join(&entry.file_name);
    if !tokio::fs::metadata(&old_path)
        .await
        .is_ok_and(|m| m.is_file())
    {
        return Err(CoreError::ModNotFound {
            name: entry.file_name.clone(),
        });
    }

    let (target_name, counterpart_name) = if old_parsed.enabled {
        (new_parsed.jar_name.clone(), new_parsed.disabled_name())
    } else {
        (new_parsed.disabled_name(), new_parsed.jar_name.clone())
    };

    let target_path = mods_dir.join(&target_name);
    // Avoid having both an enabled and a disabled file for the same version at the same time.
    let counterpart_path = mods_dir.join(&counterpart_name);

    if target_name != entry.file_name
        && tokio::fs::try_exists(&target_path)
            .await
            .map_err(|source| CoreError::Io {
                path: target_path.clone(),
                source,
            })?
    {
        return Err(CoreError::ModAlreadyExists { path: target_path });
    }

    if tokio::fs::try_exists(&counterpart_path)
        .await
        .map_err(|source| CoreError::Io {
            path: counterpart_path.clone(),
            source,
        })?
    {
        return Err(CoreError::ModAlreadyExists {
            path: counterpart_path,
        });
    }

    let tmp_dir = craftport_common::fs::TempDirGuard::create_in(mods_dir, "mod-update").map_err(
        |source| CoreError::Io {
            path: mods_dir.to_path_buf(),
            source,
        },
    )?;
    let tmp_path = tmp_dir.path().join(&target_name);

    let task = DownloadTask {
        name: file.filename.clone(),
        url: file.url.clone(),
        destination: tmp_path.clone(),
        sha1: file.sha1.clone().unwrap_or_default(),
        size: file.size,
    };

    if let Err(err) = download_file_with_progress(client, &task, download_source, on_progress).await
    {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return Err(err.into());
    }

    if let Err(source) = tokio::fs::rename(&tmp_path, &target_path).await {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return Err(CoreError::Io {
            path: target_path,
            source,
        });
    }

    if target_path != old_path
        && let Err(source) = tokio::fs::remove_file(&old_path).await
    {
        warn!(
            "Failed to remove old mod file '{}' after update, rolling back:
                {source}",
            old_path.display()
        );
        let _ = tokio::fs::remove_file(&target_path).await;
        return Err(CoreError::Io {
            path: old_path,
            source,
        });
    }

    let size = tokio::fs::metadata(&target_path)
        .await
        .map_err(|source| CoreError::Io {
            path: target_path.clone(),
            source,
        })?
        .len();

    Ok(ModEntry {
        file_name: target_name,
        display_name: new_parsed.display_name,
        path: target_path,
        enabled: old_parsed.enabled,
        size,
        jar_name: new_parsed.jar_name,
    })
}

#[derive(Debug, Clone)]
pub struct ModUpdateProgress {
    pub completed: usize,
    pub total: usize,
    /// Original jar name before updating (`ModEntry::jar_name`).
    pub jar_name: String,
    pub entry: Option<ModEntry>,
}

#[derive(Debug, Default)]
pub struct BatchModUpdateResult {
    /// Pairs of `(old_jar_name, updated_entry)`.
    pub succeeded: Vec<(String, ModEntry)>,
    pub manual: Vec<ModUpdate>,
    pub failed: Vec<(String, CoreError)>,
}

pub async fn apply_mod_updates<F>(
    client: &reqwest::Client,
    mods_dir: &Path,
    updates: &[ModUpdate],
    download_source: DownloadSource,
    max_concurrent: usize,
    mut on_progress: F,
) -> BatchModUpdateResult
where
    F: FnMut(ModUpdateProgress),
{
    let mut result = BatchModUpdateResult::default();
    let mut direct_items = Vec::new();

    for update in updates {
        match &update.download {
            ModUpdateDownload::Direct(file) => {
                direct_items.push((update.entry.clone(), file.clone()));
            }
            ModUpdateDownload::Manual { .. } => {
                result.manual.push(update.clone());
            }
        }
    }

    let total = direct_items.len();
    if total == 0 {
        return result;
    }

    let semaphore = Arc::new(Semaphore::new(max_concurrent.max(1)));
    let mut join_set = JoinSet::new();

    for (entry, file) in direct_items {
        let client = client.clone();
        let mods_dir = mods_dir.to_path_buf();
        let semaphore = Arc::clone(&semaphore);

        join_set.spawn(async move {
            let old_jar_name = entry.jar_name.clone();
            let res = match semaphore.acquire_owned().await {
                Ok(_permit) => {
                    apply_mod_update(
                        &client,
                        &mods_dir,
                        &entry,
                        &file,
                        download_source,
                        |_, _| {},
                    )
                    .await
                }
                Err(err) => Err(CoreError::Io {
                    path: mods_dir,
                    source: std::io::Error::other(err),
                }),
            };

            (old_jar_name, res)
        });
    }

    let mut completed = 0usize;
    while let Some(join_res) = join_set.join_next().await {
        completed += 1;

        match join_res {
            Ok((jar_name, Ok(new_entry))) => {
                on_progress(ModUpdateProgress {
                    completed,
                    total,
                    jar_name: jar_name.clone(),
                    entry: Some(new_entry.clone()),
                });

                result.succeeded.push((jar_name, new_entry));
            }
            Ok((jar_name, Err(err))) => {
                on_progress(ModUpdateProgress {
                    completed,
                    total,
                    jar_name: jar_name.clone(),
                    entry: None,
                });

                result.failed.push((jar_name, err));
            }
            Err(err) => {
                warn!("Background mod update task failed: {err}");
                result.failed.push((
                    "<mod_update>".to_string(),
                    CoreError::Io {
                        path: mods_dir.to_path_buf(),
                        source: std::io::Error::other(err),
                    },
                ));
            }
        }
    }

    result
}
