// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::Duration,
};

use craftport_common::cache::disk::DiskCached;
use craftport_minecraft::{
    DownloadSource, ProjectHost, ReleaseType,
    curseforge::{self, CF_API_KEY},
    modrinth,
};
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
    pub release_type: ReleaseType,
    pub date_published: String,
    pub sha1: String, // For modrinth /version_files/update
}

fn cache_path(cache_dir: &Path, sha1: &str) -> PathBuf {
    cache_dir
        .join(MOD_METADATA_CACHE_DIR)
        .join(format!("{sha1}.json"))
}

fn load_cached(cache_dir: &Path, sha1: &str) -> Option<DiskCached<Option<ModRemoteInfo>>> {
    let path = cache_path(cache_dir, sha1);
    DiskCached::load_from_file(&path).ok()
}

fn save_cached(cache_dir: &Path, sha1: &str, data: Option<ModRemoteInfo>, ttl: Duration) {
    let path = cache_path(cache_dir, sha1);
    match DiskCached::new(data, ttl).and_then(|entry| entry.save_to_file(&path)) {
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
            sha1.clone(),
            ModRemoteInfo {
                host: ProjectHost::Modrinth,
                project_id: version.project_id,
                version_id: version.id,
                title: detail.title.clone(),
                description,
                version_number,
                icon_url,
                website_url: detail.website_url(),
                release_type: version.version_type,
                date_published: version.date_published,
                sha1,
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

    if CF_API_KEY.resolve().is_none() {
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
            sha1.clone(),
            ModRemoteInfo {
                host: ProjectHost::CurseForge,
                project_id: entry.id.to_string(),
                version_id: entry.file.id.to_string(),
                title: info.name.clone(),
                description,
                version_number,
                icon_url,
                website_url: info.website_url(),
                release_type: ReleaseType::from_cf(entry.file.release_type),
                date_published: entry.file.file_date.clone(),
                sha1,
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

#[cfg(test)]
mod tests {
    use std::fs;

    use craftport_common::{fs::TempDirGuard, hash::sha1_hex};

    use super::*;

    fn sample_info(host: ProjectHost, project_id: &str, title: &str) -> ModRemoteInfo {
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

    fn write_expired_cache(cache_dir: &Path, sha1: &str, data: Option<ModRemoteInfo>) {
        let entry = DiskCached {
            cached_at: 1,
            ttl_secs: 60,
            data,
        };
        entry
            .save_to_file(&cache_path(cache_dir, sha1))
            .expect("save expired cache entry");
    }

    #[test]
    fn test_cache_roundtrip_found_not_found_and_corrupt() {
        let temp = TempDirGuard::create_in_temp("lookup_cache").expect("create temp dir");
        let sha1_found = sha1_hex(b"found-mod");
        let sha1_missing = sha1_hex(b"missing-mod");
        let sha1_corrupt = sha1_hex(b"corrupt-mod");

        assert_eq!(
            cache_path(temp.path(), &sha1_found),
            temp.path()
                .join(MOD_METADATA_CACHE_DIR)
                .join(format!("{sha1_found}.json"))
        );

        let info = sample_info(ProjectHost::Modrinth, "AANobbMI", "Sodium");
        save_cached(
            temp.path(),
            &sha1_found,
            Some(info.clone()),
            FOUND_CACHE_TTL,
        );
        let loaded_found = load_cached(temp.path(), &sha1_found).expect("load found cache");
        assert!(loaded_found.is_fresh().expect("check freshness"));
        assert_eq!(loaded_found.data, Some(info));

        save_cached(temp.path(), &sha1_missing, None, NOT_FOUND_CACHE_TTL);
        let loaded_missing = load_cached(temp.path(), &sha1_missing).expect("load none cache");
        assert!(loaded_missing.is_fresh().expect("check freshness"));
        assert_eq!(loaded_missing.data, None);

        let corrupt_path = cache_path(temp.path(), &sha1_corrupt);
        fs::write(&corrupt_path, "{not valid json").expect("write corrupt cache");
        assert!(load_cached(temp.path(), &sha1_corrupt).is_none());
    }

    #[test]
    fn test_local_scan_cache_states_force_refresh_dedup_and_missing() {
        let temp = TempDirGuard::create_in_temp("lookup_scan").expect("create temp dir");
        let mods_dir = temp.path().join("mods");
        let cache_dir = temp.path().join("cache");
        fs::create_dir_all(&mods_dir).expect("create mods dir");

        let fresh_found_path = mods_dir.join("fresh_found.jar");
        let fresh_none_path = mods_dir.join("fresh_none.jar");
        let expired_found_path = mods_dir.join("expired_found.jar");
        let uncached_a_path = mods_dir.join("uncached_a.jar");
        let uncached_b_path = mods_dir.join("uncached_b.jar");
        let missing_path = mods_dir.join("missing.jar");

        fs::write(&fresh_found_path, b"fresh-found-bytes").expect("write fresh_found");
        fs::write(&fresh_none_path, b"fresh-none-bytes").expect("write fresh_none");
        fs::write(&expired_found_path, b"expired-found-bytes").expect("write expired_found");
        // Identical contents for two different JAR files to test SHA-1 deduplication
        fs::write(&uncached_a_path, b"same-uncached-bytes").expect("write uncached_a");
        fs::write(&uncached_b_path, b"same-uncached-bytes").expect("write uncached_b");

        let sha1_fresh_found = sha1_hex(b"fresh-found-bytes");
        let sha1_fresh_none = sha1_hex(b"fresh-none-bytes");
        let sha1_expired = sha1_hex(b"expired-found-bytes");
        let sha1_uncached = sha1_hex(b"same-uncached-bytes");

        let fresh_info = sample_info(ProjectHost::Modrinth, "proj-fresh", "Fresh Mod");
        let expired_info = sample_info(ProjectHost::CurseForge, "12345", "Expired Mod");

        save_cached(
            &cache_dir,
            &sha1_fresh_found,
            Some(fresh_info.clone()),
            FOUND_CACHE_TTL,
        );
        save_cached(&cache_dir, &sha1_fresh_none, None, NOT_FOUND_CACHE_TTL);
        write_expired_cache(&cache_dir, &sha1_expired, Some(expired_info.clone()));

        let make_targets = || {
            vec![
                ("fresh_found.jar".to_string(), fresh_found_path.clone()),
                ("fresh_none.jar".to_string(), fresh_none_path.clone()),
                ("expired_found.jar".to_string(), expired_found_path.clone()),
                ("uncached_a.jar".to_string(), uncached_a_path.clone()),
                ("uncached_b.jar".to_string(), uncached_b_path.clone()),
                ("missing.jar".to_string(), missing_path.clone()),
            ]
        };

        // Normal scan (force_refresh = false)
        let scan = LocalScan::scan(make_targets(), &cache_dir, false);
        assert_eq!(scan.jar_to_sha1.len(), 5);
        assert_eq!(scan.resolved.len(), 1);
        assert_eq!(scan.resolved.get(&sha1_fresh_found), Some(&fresh_info));
        assert_eq!(scan.stale_fallback.len(), 1);
        assert_eq!(scan.stale_fallback.get(&sha1_expired), Some(&expired_info));
        let pending_sha1s: Vec<&str> = scan.pending.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(
            pending_sha1s,
            vec![sha1_expired.as_str(), sha1_uncached.as_str()]
        );

        // Forced refresh (force_refresh = true): fresh caches are moved to pending,
        // and fresh positive cache is preserved in stale_fallback.
        let forced = LocalScan::scan(make_targets(), &cache_dir, true);
        assert!(forced.resolved.is_empty());
        assert_eq!(forced.stale_fallback.len(), 2);
        assert_eq!(
            forced.stale_fallback.get(&sha1_fresh_found),
            Some(&fresh_info)
        );
        assert_eq!(
            forced.stale_fallback.get(&sha1_expired),
            Some(&expired_info)
        );
        let forced_pending: Vec<&str> = forced.pending.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(
            forced_pending,
            vec![
                sha1_fresh_found.as_str(),
                sha1_fresh_none.as_str(),
                sha1_expired.as_str(),
                sha1_uncached.as_str(),
            ]
        );
    }

    #[tokio::test]
    async fn test_resolve_mods_metadata_empty_and_all_cached_offline() {
        let temp = TempDirGuard::create_in_temp("lookup_resolve").expect("create temp dir");
        let mods_dir = temp.path().join("mods");
        let cache_dir = temp.path().join("cache");
        fs::create_dir_all(&mods_dir).expect("create mods dir");
        let client = reqwest::Client::new();

        // Empty entries returns empty map immediately.
        let empty =
            resolve_mods_metadata(&client, &[], &cache_dir, DownloadSource::Official, false).await;
        assert!(empty.is_empty());

        let mod_a_path = mods_dir.join("sodium.jar");
        let mod_b_path = mods_dir.join("sodium-copy.jar.disabled");
        let mod_none_path = mods_dir.join("custom.jar");
        fs::write(&mod_a_path, b"sodium-jar-data").expect("write mod_a");
        fs::write(&mod_b_path, b"sodium-jar-data").expect("write mod_b");
        fs::write(&mod_none_path, b"custom-mod-data").expect("write mod_none");

        let sha1_sodium = sha1_hex(b"sodium-jar-data");
        let sha1_custom = sha1_hex(b"custom-mod-data");
        let sodium_info = sample_info(ProjectHost::Modrinth, "AANobbMI", "Sodium");

        save_cached(
            &cache_dir,
            &sha1_sodium,
            Some(sodium_info.clone()),
            FOUND_CACHE_TTL,
        );
        save_cached(&cache_dir, &sha1_custom, None, NOT_FOUND_CACHE_TTL);

        let entries = vec![
            ModEntry {
                file_name: "sodium.jar".to_string(),
                display_name: "sodium".to_string(),
                path: mod_a_path,
                enabled: true,
                size: 15,
                jar_name: "sodium.jar".to_string(),
            },
            ModEntry {
                file_name: "sodium-copy.jar.disabled".to_string(),
                display_name: "sodium-copy".to_string(),
                path: mod_b_path,
                enabled: false,
                size: 15,
                jar_name: "sodium-copy.jar".to_string(),
            },
            ModEntry {
                file_name: "custom.jar".to_string(),
                display_name: "custom".to_string(),
                path: mod_none_path,
                enabled: true,
                size: 15,
                jar_name: "custom.jar".to_string(),
            },
        ];

        let resolved = resolve_mods_metadata(
            &client,
            &entries,
            &cache_dir,
            DownloadSource::Official,
            false,
        )
        .await;

        assert_eq!(resolved.len(), 2);
        assert_eq!(resolved.get("sodium.jar"), Some(&sodium_info));
        assert_eq!(resolved.get("sodium-copy.jar"), Some(&sodium_info));
        assert!(!resolved.contains_key("custom.jar"));
    }
}
