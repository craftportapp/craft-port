// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::Duration,
};

use craftport_minecraft::{Cached, DownloadSource, ProjectHost, curseforge, modrinth};
use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::mods::ModEntry;

const MOD_METADATA_CACHE_DIR: &str = "mod-metadata";
const FOUND_CACHE_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
const NOT_FOUND_CACHE_TTL: Duration = Duration::from_secs(24 * 3600);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModRemoteInfo {
    pub host: ProjectHost,
    pub project_id: String,
    pub version_id: String,
    pub title: String,
    pub description: Option<String>,
    pub version_number: Option<String>,
    pub icon_url: Option<String>,
    pub website_url: Option<String>,
}

fn cache_path(cache_dir: &Path, sha1: &str) -> PathBuf {
    cache_dir
        .join(MOD_METADATA_CACHE_DIR)
        .join(format!("{sha1}.json"))
}

fn load_cached(cache_dir: &Path, sha1: &str) -> Option<Cached<Option<ModRemoteInfo>>> {
    let path = cache_path(cache_dir, sha1);
    Cached::load_from_file(&path).ok()
}

fn save_cached(cache_dir: &Path, sha1: &str, data: Option<ModRemoteInfo>, ttl: Duration) {
    let path = cache_path(cache_dir, sha1);
    match Cached::new(data, ttl).and_then(|entry| entry.save_to_file(&path)) {
        Ok(()) => {}
        Err(err) => warn!(
            "Failed to save mod metadata cache {}: {err}",
            path.display()
        ),
    }
}

async fn lookup_modrinth(
    client: &reqwest::Client,
    hashes: &[String],
    cache_dir: &Path,
    download_source: DownloadSource,
    force_refresh: bool,
) -> Option<HashMap<String, ModRemoteInfo>> {
    if hashes.is_empty() {
        return Some(HashMap::new());
    }

    let versions = match modrinth::fetch_versions_by_sha1(client, hashes).await {
        Ok(versions) => versions,
        Err(err) => {
            warn!("Failed to look up mods on Modrinth by SHA-1: {err}");
            return None;
        }
    };

    if versions.is_empty() {
        return Some(HashMap::new());
    }

    let project_ids: Vec<String> = versions.values().map(|v| v.project_id.clone()).collect();
    let details = match modrinth::ProjectDetail::fetch_batch_with_cache(
        client,
        &project_ids,
        cache_dir,
        download_source,
        force_refresh,
    )
    .await
    {
        Ok(details) => details,
        Err(err) => {
            warn!("Failed to fetch Modrinth project details: {err}");
            return None;
        }
    };

    let details_by_id: HashMap<&str, &modrinth::ProjectDetail> =
        details.iter().map(|d| (d.id.as_str(), d)).collect();

    let mut matched = HashMap::with_capacity(versions.len());
    for (sha1, version) in versions {
        let Some(detail) = details_by_id.get(version.project_id.as_str()) else {
            continue;
        };

        let description =
            (!detail.description.trim().is_empty()).then(|| detail.description.clone());
        let version_number =
            (!version.version_number.trim().is_empty()).then_some(version.version_number);
        let icon_url = detail.icon_url.clone().filter(|u| !u.trim().is_empty());

        matched.insert(
            sha1.to_ascii_lowercase(),
            ModRemoteInfo {
                host: ProjectHost::Modrinth,
                project_id: version.project_id,
                version_id: version.id,
                title: detail.title.clone(),
                description,
                version_number,
                icon_url,
                website_url: detail.website_url(),
            },
        );
    }

    Some(matched)
}

#[derive(Default)]
struct CurseForgeLookup {
    /// Mods that matched and successfully retrieved project details (sha1 -> info)
    matched: HashMap<String, ModRemoteInfo>,
    /// SHA-1s confirmed absent on CurseForge after fingerprinting and API lookup succeeded or CurseForge is skipped due to missing API key.
    not_found: HashSet<String>,
}

async fn lookup_curseforge(
    client: &reqwest::Client,
    items: &[(String, PathBuf)],
    cache_dir: &Path,
    force_refresh: bool,
) -> CurseForgeLookup {
    if items.is_empty() {
        return CurseForgeLookup::default();
    }

    if curseforge::api_key().is_none() {
        let not_found = items.iter().map(|(sha1, _)| sha1.clone()).collect();

        return CurseForgeLookup {
            matched: HashMap::new(),
            not_found,
        };
    }

    let targets = items.to_vec();

    let fingerprinted = match tokio::task::spawn_blocking(move || {
        let mut out = Vec::with_capacity(targets.len());
        for (sha1, path) in targets {
            match craftport_common::hash::curseforge_fingerprint_file(&path) {
                Ok(fp) => out.push((sha1, fp)),
                Err(err) => warn!(
                    "Failed to compute CurseForge fingerprint for {}: {err}",
                    path.display()
                ),
            }
        }

        out
    })
    .await
    {
        Ok(list) => list,
        Err(err) => {
            warn!("CurseForge fingerprint task failed: {err}");
            return CurseForgeLookup::default();
        }
    };

    if fingerprinted.is_empty() {
        return CurseForgeLookup::default();
    }

    let fingerprints: Vec<u32> = fingerprinted.iter().map(|(_, fp)| *fp).collect();
    let matches = match curseforge::fetch_fingerprints(client, &fingerprints).await {
        Ok(matches) => matches,
        Err(err) => {
            warn!("Failed to look up mods on CurseForge by fingerprint: {err}");
            return CurseForgeLookup::default();
        }
    };

    if matches.is_empty() {
        return CurseForgeLookup {
            matched: HashMap::new(),
            not_found: fingerprinted.into_iter().map(|(sha1, _)| sha1).collect(),
        };
    }

    let mod_ids: Vec<u64> = matches.values().map(|m| m.id).collect();
    let projects = match curseforge::fetch_projects_batch_with_cache(
        client,
        &mod_ids,
        cache_dir,
        force_refresh,
    )
    .await
    {
        Ok(projects) => projects,
        Err(err) => {
            warn!("Failed to fetch CurseForge project details: {err}");
            return CurseForgeLookup::default();
        }
    };
    let projects_by_id: HashMap<u64, &curseforge::ModInfo> =
        projects.iter().map(|p| (p.id, p)).collect();

    let mut matched = HashMap::with_capacity(matches.len());
    let mut not_found = HashSet::new();

    for (sha1, fp) in fingerprinted {
        let Some(entry) = matches.get(&fp) else {
            // Fingerprint computed and queried; confirmed no match on CurseForge.
            not_found.insert(sha1);
            continue;
        };
        let Some(info) = projects_by_id.get(&entry.id) else {
            continue;
        };

        let description = (!info.summary.trim().is_empty()).then(|| info.summary.clone());
        let version_number =
            (!entry.file.display_name.trim().is_empty()).then(|| entry.file.display_name.clone());
        let icon_url = info.logo.as_ref().and_then(|logo| {
            logo.thumbnail_url
                .as_deref()
                .map(str::trim)
                .filter(|u| !u.is_empty())
                .or_else(|| logo.url.as_deref().map(str::trim).filter(|u| !u.is_empty()))
                .map(str::to_string)
        });

        matched.insert(
            sha1,
            ModRemoteInfo {
                host: ProjectHost::CurseForge,
                project_id: entry.id.to_string(),
                version_id: entry.file.id.to_string(),
                title: info.name.clone(),
                description,
                version_number,
                icon_url,
                website_url: info.website_url(),
            },
        );
    }

    CurseForgeLookup { matched, not_found }
}

struct LocalScan {
    jar_to_sha1: Vec<(String, String)>,
    resolved: HashMap<String, ModRemoteInfo>,
    stale_fallback: HashMap<String, ModRemoteInfo>,
    pending: Vec<(String, PathBuf)>,
}

impl LocalScan {
    fn scan(targets: Vec<(String, PathBuf)>, cache_dir: &Path, force_refresh: bool) -> LocalScan {
        let mut jar_to_sha1 = Vec::with_capacity(targets.len());
        let mut resolved = HashMap::new();
        let mut stale_fallback = HashMap::new();
        let mut pending = Vec::new();
        let mut seen_sha1 = HashSet::with_capacity(targets.len());

        for (jar_name, path) in targets {
            let sha1 = match craftport_common::hash::sha1_file(&path) {
                Ok(sha1) => sha1,
                Err(err) => {
                    warn!("Failed to compute SHA-1 for {}: {err}", path.display());
                    continue;
                }
            };

            jar_to_sha1.push((jar_name, sha1.clone()));
            if !seen_sha1.insert(sha1.clone()) {
                continue;
            }

            if let Some(cached) = load_cached(cache_dir, &sha1) {
                if !force_refresh && cached.is_fresh().unwrap_or(false) {
                    if let Some(info) = cached.data {
                        resolved.insert(sha1, info);
                    }
                    continue;
                }
                if let Some(info) = cached.data {
                    stale_fallback.insert(sha1.clone(), info);
                }
            }

            pending.push((sha1, path));
        }

        Self {
            jar_to_sha1,
            resolved,
            stale_fallback,
            pending,
        }
    }
}

/// Resolves remote metadata (Modrinth first, CurseForge fallback) for local mods.
/// Returns a map keyed by `ModEntry::jar_name`.
pub async fn resolve_mods_metadata(
    client: &reqwest::Client,
    entries: &[ModEntry],
    cache_dir: &Path,
    download_source: DownloadSource,
    force_refresh: bool,
) -> HashMap<String, ModRemoteInfo> {
    if entries.is_empty() {
        return HashMap::new();
    }

    let targets: Vec<(String, PathBuf)> = entries
        .iter()
        .map(|e| (e.jar_name.clone(), e.path.clone()))
        .collect();
    let scan_cache_dir = cache_dir.to_path_buf();

    let mut scan = match tokio::task::spawn_blocking(move || {
        LocalScan::scan(targets, &scan_cache_dir, force_refresh)
    })
    .await
    {
        Ok(scan) => scan,
        Err(err) => {
            warn!("Local mod hash scan task failed: {err}");
            return HashMap::new();
        }
    };

    if !scan.pending.is_empty() {
        let mut to_cache: Vec<(String, Option<ModRemoteInfo>, Duration)> = Vec::new();

        let modrinth_hashes: Vec<String> =
            scan.pending.iter().map(|(sha1, _)| sha1.clone()).collect();
        let modrinth_res = lookup_modrinth(
            client,
            &modrinth_hashes,
            cache_dir,
            download_source,
            force_refresh,
        )
        .await;

        let modrinth_ok = modrinth_res.is_some();
        if let Some(found) = modrinth_res {
            for (sha1, info) in found {
                to_cache.push((sha1.clone(), Some(info.clone()), FOUND_CACHE_TTL));
                scan.resolved.insert(sha1, info);
            }
        }

        let cf_pending: Vec<(String, PathBuf)> = scan
            .pending
            .iter()
            .filter(|(sha1, _)| !scan.resolved.contains_key(sha1))
            .cloned()
            .collect();

        let cf_res = lookup_curseforge(client, &cf_pending, cache_dir, force_refresh).await;

        for (sha1, info) in cf_res.matched {
            to_cache.push((sha1.clone(), Some(info.clone()), FOUND_CACHE_TTL));
            scan.resolved.insert(sha1, info);
        }

        // Negative cache only when both platforms succeeded; otherwise fall back to stale cache
        for (sha1, _) in &scan.pending {
            if scan.resolved.contains_key(sha1) {
                continue;
            }
            if modrinth_ok && cf_res.not_found.contains(sha1) {
                to_cache.push((sha1.clone(), None, NOT_FOUND_CACHE_TTL));
            } else if let Some(stale) = scan.stale_fallback.remove(sha1) {
                scan.resolved.insert(sha1.clone(), stale);
            }
        }

        if !to_cache.is_empty() {
            let write_cache_dir = cache_dir.to_path_buf();
            let _ = tokio::task::spawn_blocking(move || {
                for (sha1, data, ttl) in to_cache {
                    save_cached(&write_cache_dir, &sha1, data, ttl);
                }
            })
            .await;
        }
    }

    scan.jar_to_sha1
        .into_iter()
        .filter_map(|(jar_name, sha1)| {
            scan.resolved
                .get(&sha1)
                .cloned()
                .map(|info| (jar_name, info))
        })
        .collect()
}
