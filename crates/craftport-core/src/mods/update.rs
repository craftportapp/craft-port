// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use craftport_common::fs::is_safe_filename;
use craftport_minecraft::curseforge::CF_API_KEY;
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
    if items.is_empty() || CF_API_KEY.resolve().is_none() {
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

/// Check whether the mod has a new version and return the key as the name of the jar (remove the .disabled one)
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
        return Err(err.into());
    }

    if let Err(source) = tokio::fs::rename(&tmp_path, &target_path).await {
        return Err(CoreError::Io {
            path: target_path,
            source,
        });
    }

    if target_path != old_path
        && let Err(source) = tokio::fs::remove_file(&old_path).await
    {
        warn!(
            "Failed to remove old mod file '{}' after update, rolling back: {source}",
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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use craftport_common::{fs::TempDirGuard, hash::sha1_hex};
    use craftport_minecraft::{
        curseforge::{FileHash, ModFile},
        modrinth::{FileHashes, ProjectVersion, VersionFile},
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    fn sample_entry(mods_dir: &Path, file_name: &str, content: &[u8]) -> ModEntry {
        let parsed = crate::mods::ModName::parse(file_name).expect("valid mod file name");
        let path = mods_dir.join(file_name);
        fs::write(&path, content).expect("write mod file");
        ModEntry {
            file_name: file_name.to_string(),
            display_name: parsed.display_name,
            path,
            enabled: parsed.enabled,
            size: content.len() as u64,
            jar_name: parsed.jar_name,
        }
    }

    fn sample_remote_info(host: ProjectHost, project_id: &str) -> ModRemoteInfo {
        ModRemoteInfo {
            host,
            project_id: project_id.to_string(),
            version_id: "ver-1".to_string(),
            title: "Sample Mod".to_string(),
            description: None,
            version_number: Some("1.0.0".to_string()),
            icon_url: None,
            website_url: Some("https://www.curseforge.com/minecraft/mc-mods/sample/".to_string()),
            release_type: ReleaseType::Release,
            date_published: "2026-01-01T00:00:00Z".to_string(),
            sha1: "0000000000000000000000000000000000000000".to_string(),
        }
    }

    fn sample_modrinth_version(id: &str, version_number: &str, filename: &str) -> ProjectVersion {
        ProjectVersion {
            id: id.to_string(),
            project_id: "proj-1".to_string(),
            name: "Fallback Name".to_string(),
            version_number: version_number.to_string(),
            changelog: None,
            dependencies: Vec::new(),
            game_versions: vec!["1.21.1".to_string()],
            version_type: ReleaseType::Beta,
            loaders: vec!["fabric".to_string()],
            featured: false,
            date_published: "2026-02-01T00:00:00Z".to_string(),
            downloads: 10,
            files: vec![VersionFile {
                hashes: FileHashes {
                    sha1: Some("abc".to_string()),
                    sha512: Some("def".to_string()),
                },
                url: format!("https://cdn.modrinth.com/{filename}"),
                filename: filename.to_string(),
                primary: true,
                size: 123,
            }],
        }
    }

    fn sample_cf_file(id: u64, file_name: &str, download_url: Option<&str>) -> ModFile {
        ModFile {
            id,
            mod_id: 42,
            display_name: "2.0.0".to_string(),
            file_name: file_name.to_string(),
            release_type: 2,
            file_date: "2026-02-01T00:00:00Z".to_string(),
            file_length: 456,
            download_count: 10,
            download_url: download_url.map(str::to_string),
            game_versions: vec!["1.21.1".to_string()],
            hashes: vec![FileHash {
                value: "deadbeef".to_string(),
                algo: 1,
            }],
            dependencies: Vec::new(),
            file_fingerprint: 0,
        }
    }

    async fn spawn_file_server(
        routes: HashMap<String, (u16, Vec<u8>)>,
    ) -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock file server");
        let addr = listener.local_addr().expect("local addr");

        let handle = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let routes = routes.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 1024];
                    loop {
                        let Ok(n) = stream.read(&mut tmp).await else {
                            return;
                        };
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                            break;
                        }
                    }
                    let req_str = String::from_utf8_lossy(&buf);
                    let path = req_str
                        .lines()
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .unwrap_or("/");

                    let (status, body) = routes
                        .get(path)
                        .cloned()
                        .unwrap_or_else(|| (404, b"not found".to_vec()));
                    let reason = match status {
                        200 => "OK",
                        404 => "Not Found",
                        _ => "Error",
                    };
                    let header = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(header.as_bytes()).await;
                    let _ = stream.write_all(&body).await;
                    let _ = stream.flush().await;
                });
            }
        });

        (format!("http://{addr}"), handle)
    }

    fn test_client() -> reqwest::Client {
        reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("build test client")
    }

    #[test]
    fn test_update_loaders_and_date_comparisons() {
        assert!(update_loaders(ModLoader::Vanilla).is_empty());
        assert_eq!(update_loaders(ModLoader::Fabric), &["fabric"]);
        assert_eq!(update_loaders(ModLoader::Quilt), &["quilt", "fabric"]);
        assert_eq!(update_loaders(ModLoader::Forge), &["forge"]);
        assert_eq!(update_loaders(ModLoader::NeoForge), &["neoforge"]);

        assert_eq!(
            date_to_second(" 2026-02-01T12:34:56.789Z "),
            Some("2026-02-01T12:34:56")
        );
        assert_eq!(date_to_second("short"), None);

        assert!(is_newer_date(
            "2026-02-01T12:34:57Z",
            "2026-02-01T12:34:56Z"
        ));
        assert!(!is_newer_date(
            "2026-02-01T12:34:56Z",
            "2026-02-01T12:34:56Z"
        ));
        assert!(!is_newer_date(
            "2026-02-01T12:34:55Z",
            "2026-02-01T12:34:56Z"
        ));
        // Invalid candidate date is rejected even if current date is invalid.
        assert!(!is_newer_date("invalid", "invalid"));
        // Missing/invalid cached date falls back to allowing update.
        assert!(is_newer_date("2026-02-01T12:34:56Z", "0"));
    }

    #[test]
    fn test_modrinth_and_curseforge_update_conversions() {
        let temp = TempDirGuard::create_in_temp("update_conv").expect("create temp dir");
        let entry = sample_entry(temp.path(), "sodium-1.0.jar", b"old");

        // Modrinth: unsafe or non-jar filenames are rejected.
        let mut mr_info = sample_remote_info(ProjectHost::Modrinth, "proj-1");
        mr_info.version_number = None;
        let bad_path_ver = sample_modrinth_version("ver-2", "2.0.0", "../evil.jar");
        assert!(modrinth_version_to_update(&entry, &mr_info, &bad_path_ver).is_none());

        let non_jar_ver = sample_modrinth_version("ver-2", "2.0.0", "sodium-2.0.zip");
        assert!(modrinth_version_to_update(&entry, &mr_info, &non_jar_ver).is_none());

        // Blank version_number falls back to version.name; missing remote version_number falls back to display_name.
        let ok_ver = sample_modrinth_version("ver-2", "   ", "sodium-2.0.jar");
        let mr_update =
            modrinth_version_to_update(&entry, &mr_info, &ok_ver).expect("valid modrinth update");
        assert_eq!(mr_update.current_version, "sodium-1.0");
        assert_eq!(mr_update.latest_version, "Fallback Name");
        assert_eq!(mr_update.latest_release_type, ReleaseType::Beta);
        assert!(matches!(mr_update.download, ModUpdateDownload::Direct(_)));

        // CurseForge: direct download vs manual download fallback URL.
        let mut cf_info = sample_remote_info(ProjectHost::CurseForge, "42");
        let direct_cf = sample_cf_file(10, "sodium-2.0.jar", Some("https://example.com/2.jar"));
        let direct_upd =
            curseforge_file_to_update(&entry, &cf_info, 42, &direct_cf).expect("direct cf update");
        assert!(matches!(direct_upd.download, ModUpdateDownload::Direct(_)));

        let manual_cf = sample_cf_file(11, "sodium-2.1.jar", Some("   "));
        let manual_upd = curseforge_file_to_update(&entry, &cf_info, 42, &manual_cf)
            .expect("manual cf update with website_url");
        assert_eq!(
            manual_upd.download,
            ModUpdateDownload::Manual {
                page_url: "https://www.curseforge.com/minecraft/mc-mods/sample/files/11"
                    .to_string(),
                filename: "sodium-2.1.jar".to_string(),
            }
        );

        cf_info.website_url = None;
        let manual_fallback = curseforge_file_to_update(&entry, &cf_info, 42, &manual_cf)
            .expect("manual cf update fallback url");
        assert_eq!(
            manual_fallback.download,
            ModUpdateDownload::Manual {
                page_url: "https://www.curseforge.com/projects/42/files/11".to_string(),
                filename: "sodium-2.1.jar".to_string(),
            }
        );

        let unsafe_cf = sample_cf_file(12, "sub/mod.jar", Some("https://example.com/2.jar"));
        assert!(curseforge_file_to_update(&entry, &cf_info, 42, &unsafe_cf).is_none());
    }

    #[tokio::test]
    async fn test_check_mod_updates_early_returns() {
        let temp = TempDirGuard::create_in_temp("update_check_early").expect("create temp dir");
        let entry = sample_entry(temp.path(), "sodium-1.0.jar", b"old");
        let mut remote_info = HashMap::new();
        remote_info.insert(
            entry.jar_name.clone(),
            sample_remote_info(ProjectHost::Modrinth, "proj-1"),
        );

        let client = reqwest::Client::new();
        let cache_dir = temp.path().join("cache");

        // Vanilla loader returns empty immediately.
        let vanilla = check_mod_updates(
            &client,
            std::slice::from_ref(&entry),
            &remote_info,
            "1.21.1",
            ModLoader::Vanilla,
            &cache_dir,
            DownloadSource::Official,
        )
        .await
        .expect("vanilla check succeeds");
        assert!(vanilla.is_empty());

        // Empty entries returns empty immediately.
        let empty = check_mod_updates(
            &client,
            &[],
            &remote_info,
            "1.21.1",
            ModLoader::Fabric,
            &cache_dir,
            DownloadSource::Official,
        )
        .await
        .expect("empty entries succeeds");
        assert!(empty.is_empty());

        // Blank game version returns empty immediately.
        let blank_gv = check_mod_updates(
            &client,
            std::slice::from_ref(&entry),
            &remote_info,
            "   ",
            ModLoader::Fabric,
            &cache_dir,
            DownloadSource::Official,
        )
        .await
        .expect("blank game version succeeds");
        assert!(blank_gv.is_empty());

        // Entries with no matching remote_info do not issue any HTTP requests.
        let no_remote = check_mod_updates(
            &client,
            &[entry],
            &HashMap::new(),
            "1.21.1",
            ModLoader::Fabric,
            &cache_dir,
            DownloadSource::Official,
        )
        .await
        .expect("missing remote info succeeds");
        assert!(no_remote.is_empty());
    }

    #[tokio::test]
    async fn test_apply_mod_update_enabled_disabled_overwrite_and_errors() {
        let temp = TempDirGuard::create_in_temp("apply_mod_update").expect("create temp dir");
        let mods_dir = temp.path().join("mods");
        fs::create_dir_all(&mods_dir).expect("create mods dir");

        let new_bytes = b"new-mod-jar-bytes".to_vec();
        let new_sha1 = sha1_hex(&new_bytes);
        let overwrite_bytes = b"overwritten-bytes".to_vec();
        let overwrite_sha1 = sha1_hex(&overwrite_bytes);

        let mut routes = HashMap::new();
        routes.insert("/new.jar".to_string(), (200, new_bytes.clone()));
        routes.insert("/same.jar".to_string(), (200, overwrite_bytes.clone()));
        routes.insert("/bad-hash.jar".to_string(), (200, b"tampered".to_vec()));

        let (base_url, server) = spawn_file_server(routes).await;
        let client = test_client();

        // 1. Enabled mod updates to new filename and removes old jar.
        let enabled_entry = sample_entry(&mods_dir, "foo-1.0.jar", b"old-foo");
        let asset_new = AssetFile {
            url: format!("{base_url}/new.jar"),
            filename: "foo-2.0.jar".to_string(),
            size: new_bytes.len() as u64,
            sha1: Some(new_sha1.clone()),
            sha512: None,
        };
        let mut progress_seen = false;
        let updated = apply_mod_update(
            &client,
            &mods_dir,
            &enabled_entry,
            &asset_new,
            DownloadSource::Official,
            |done, total| {
                if done > 0 && total > 0 {
                    progress_seen = true;
                }
            },
        )
        .await
        .expect("enabled update succeeds");

        assert!(progress_seen);
        assert_eq!(updated.file_name, "foo-2.0.jar");
        assert_eq!(updated.jar_name, "foo-2.0.jar");
        assert_eq!(updated.display_name, "foo-2.0");
        assert!(updated.enabled);
        assert!(!mods_dir.join("foo-1.0.jar").exists());
        assert_eq!(fs::read(mods_dir.join("foo-2.0.jar")).unwrap(), new_bytes);

        // 2. Disabled mod preserves `.disabled` suffix on updated file.
        let disabled_entry = sample_entry(&mods_dir, "bar-1.0.jar.disabled", b"old-bar");
        let asset_bar = AssetFile {
            url: format!("{base_url}/new.jar"),
            filename: "bar-2.0.jar".to_string(),
            size: new_bytes.len() as u64,
            sha1: Some(new_sha1.clone()),
            sha512: None,
        };
        let updated_disabled = apply_mod_update(
            &client,
            &mods_dir,
            &disabled_entry,
            &asset_bar,
            DownloadSource::Official,
            |_, _| {},
        )
        .await
        .expect("disabled update succeeds");

        assert_eq!(updated_disabled.file_name, "bar-2.0.jar.disabled");
        assert_eq!(updated_disabled.jar_name, "bar-2.0.jar");
        assert!(!updated_disabled.enabled);
        assert!(!mods_dir.join("bar-1.0.jar.disabled").exists());
        assert!(mods_dir.join("bar-2.0.jar.disabled").exists());

        // 3. Same filename overwrites in place.
        let same_entry = sample_entry(&mods_dir, "same.jar", b"old-same");
        let asset_same = AssetFile {
            url: format!("{base_url}/same.jar"),
            filename: "same.jar".to_string(),
            size: overwrite_bytes.len() as u64,
            sha1: Some(overwrite_sha1),
            sha512: None,
        };
        let updated_same = apply_mod_update(
            &client,
            &mods_dir,
            &same_entry,
            &asset_same,
            DownloadSource::Official,
            |_, _| {},
        )
        .await
        .expect("same-name overwrite succeeds");
        assert_eq!(updated_same.file_name, "same.jar");
        assert_eq!(
            fs::read(mods_dir.join("same.jar")).unwrap(),
            overwrite_bytes
        );

        // 4. Error cases: invalid old/new filenames, missing mod, existing target & counterpart, SHA-1 mismatch.
        let bad_old = ModEntry {
            file_name: "../bad.jar".to_string(),
            display_name: "bad".to_string(),
            path: PathBuf::from("../bad.jar"),
            enabled: true,
            size: 0,
            jar_name: "../bad.jar".to_string(),
        };
        assert!(matches!(
            apply_mod_update(
                &client,
                &mods_dir,
                &bad_old,
                &asset_new,
                DownloadSource::Official,
                |_, _| {},
            )
            .await,
            Err(CoreError::InvalidFileName { .. })
        ));

        let bad_new_asset = AssetFile {
            filename: "foo-2.0.jar.disabled".to_string(),
            ..asset_new.clone()
        };
        assert!(matches!(
            apply_mod_update(
                &client,
                &mods_dir,
                &updated,
                &bad_new_asset,
                DownloadSource::Official,
                |_, _| {},
            )
            .await,
            Err(CoreError::InvalidFileName { .. })
        ));

        let missing_entry = ModEntry {
            file_name: "missing.jar".to_string(),
            display_name: "missing".to_string(),
            path: mods_dir.join("missing.jar"),
            enabled: true,
            size: 0,
            jar_name: "missing.jar".to_string(),
        };
        assert!(matches!(
            apply_mod_update(
                &client,
                &mods_dir,
                &missing_entry,
                &asset_new,
                DownloadSource::Official,
                |_, _| {},
            )
            .await,
            Err(CoreError::ModNotFound { .. })
        ));

        // Target already exists.
        let src_entry = sample_entry(&mods_dir, "src.jar", b"src");
        let conflict_target = AssetFile {
            filename: "foo-2.0.jar".to_string(),
            ..asset_new.clone()
        };
        assert!(matches!(
            apply_mod_update(
                &client,
                &mods_dir,
                &src_entry,
                &conflict_target,
                DownloadSource::Official,
                |_, _| {},
            )
            .await,
            Err(CoreError::ModAlreadyExists { .. })
        ));

        // Counterpart (disabled version of target) already exists.
        let conflict_counterpart = AssetFile {
            filename: "bar-2.0.jar".to_string(),
            ..asset_new.clone()
        };
        assert!(matches!(
            apply_mod_update(
                &client,
                &mods_dir,
                &src_entry,
                &conflict_counterpart,
                DownloadSource::Official,
                |_, _| {},
            )
            .await,
            Err(CoreError::ModAlreadyExists { .. })
        ));

        // SHA-1 mismatch leaves old file untouched.
        let mismatch_asset = AssetFile {
            url: format!("{base_url}/bad-hash.jar"),
            filename: "src-2.0.jar".to_string(),
            size: 8,
            sha1: Some(new_sha1),
            sha512: None,
        };
        assert!(
            apply_mod_update(
                &client,
                &mods_dir,
                &src_entry,
                &mismatch_asset,
                DownloadSource::Official,
                |_, _| {},
            )
            .await
            .is_err()
        );
        assert!(mods_dir.join("src.jar").exists());
        assert!(!mods_dir.join("src-2.0.jar").exists());

        server.abort();
    }

    #[tokio::test]
    async fn test_apply_mod_updates_batch_mixed_and_partial_failure() {
        let temp = TempDirGuard::create_in_temp("apply_mod_updates").expect("create temp dir");
        let mods_dir = temp.path().join("mods");
        fs::create_dir_all(&mods_dir).expect("create mods dir");

        let ok_bytes = b"batch-ok-bytes".to_vec();
        let ok_sha1 = sha1_hex(&ok_bytes);

        let mut routes = HashMap::new();
        routes.insert("/ok.jar".to_string(), (200, ok_bytes.clone()));
        routes.insert("/fail.jar".to_string(), (404, b"missing".to_vec()));

        let (base_url, server) = spawn_file_server(routes).await;
        let client = test_client();

        let ok_entry = sample_entry(&mods_dir, "ok-1.0.jar", b"old-ok");
        let fail_entry = sample_entry(&mods_dir, "fail-1.0.jar", b"old-fail");
        let manual_entry = sample_entry(&mods_dir, "manual-1.0.jar", b"old-manual");

        let updates = vec![
            ModUpdate {
                entry: ok_entry,
                host: ProjectHost::Modrinth,
                project_id: "p1".to_string(),
                title: "OK Mod".to_string(),
                current_version: "1.0".to_string(),
                latest_version: "2.0".to_string(),
                latest_release_type: ReleaseType::Release,
                download: ModUpdateDownload::Direct(AssetFile {
                    url: format!("{base_url}/ok.jar"),
                    filename: "ok-2.0.jar".to_string(),
                    size: ok_bytes.len() as u64,
                    sha1: Some(ok_sha1),
                    sha512: None,
                }),
            },
            ModUpdate {
                entry: fail_entry,
                host: ProjectHost::Modrinth,
                project_id: "p2".to_string(),
                title: "Fail Mod".to_string(),
                current_version: "1.0".to_string(),
                latest_version: "2.0".to_string(),
                latest_release_type: ReleaseType::Release,
                download: ModUpdateDownload::Direct(AssetFile {
                    url: format!("{base_url}/fail.jar"),
                    filename: "fail-2.0.jar".to_string(),
                    size: 10,
                    sha1: None,
                    sha512: None,
                }),
            },
            ModUpdate {
                entry: manual_entry,
                host: ProjectHost::CurseForge,
                project_id: "99".to_string(),
                title: "Manual Mod".to_string(),
                current_version: "1.0".to_string(),
                latest_version: "2.0".to_string(),
                latest_release_type: ReleaseType::Release,
                download: ModUpdateDownload::Manual {
                    page_url: "https://www.curseforge.com/projects/99/files/1".to_string(),
                    filename: "manual-2.0.jar".to_string(),
                },
            },
        ];

        let mut progress_events = Vec::new();
        let res = apply_mod_updates(
            &client,
            &mods_dir,
            &updates,
            DownloadSource::Official,
            0, // clamps to 1
            |prog| progress_events.push(prog),
        )
        .await;

        assert_eq!(res.succeeded.len(), 1);
        assert_eq!(res.succeeded[0].0, "ok-1.0.jar");
        assert_eq!(res.succeeded[0].1.file_name, "ok-2.0.jar");

        assert_eq!(res.failed.len(), 1);
        assert_eq!(res.failed[0].0, "fail-1.0.jar");

        assert_eq!(res.manual.len(), 1);
        assert_eq!(res.manual[0].entry.jar_name, "manual-1.0.jar");

        assert_eq!(progress_events.len(), 2);
        assert_eq!(progress_events[0].completed, 1);
        assert_eq!(progress_events[1].completed, 2);
        assert_eq!(progress_events[1].total, 2);

        server.abort();
    }
}
