// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;

use craftport_common::keyring::CachedSecret;
use serde::{Deserialize, Serialize};

use crate::{
    AssetDependency, AssetFile, AssetFilterState, AssetItemData, AssetVersion, DependencyType,
    MinecraftError, ProjectHost, ProjectType, ReleaseType, Result, SearchIndex,
};

pub const CURSEFORGE_API_BASE_URL: &str = "https://api.curseforge.com/v1";
pub const MINECRAFT_GAME_ID: u32 = 432;
pub const CURSEFORGE_API_KEY: Option<&'static str> = option_env!("CURSEFORGE_API_KEY");

pub static CF_API_KEY: CachedSecret = CachedSecret::new(
    "Craft Port (CurseForge API Key)",
    "kind",
    "curseforge-api-key",
    "CURSEFORGE_API_KEY",
    CURSEFORGE_API_KEY,
);

fn require_api_key() -> Result<String> {
    CF_API_KEY
        .resolve()
        .ok_or(MinecraftError::CurseForgeApiKeyMissing)
}

// Oh look, a magic number. The world is saved.
pub fn mod_loader_type(loader: &str) -> Option<u32> {
    match loader.trim().to_ascii_lowercase().as_str() {
        "forge" => Some(1),
        "fabric" => Some(4),
        "quilt" => Some(5),
        "neoforge" => Some(6),
        _ => None,
    }
}

/// Search parameters for CurseForge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchParams {
    pub query: String,
    pub project_type: ProjectType,
    pub game_version: Option<String>,
    pub loader: Option<String>,
    pub category_id: Option<u32>,
    pub sort_by: SearchIndex,
    pub offset: u32,
    pub limit: u32,
}

impl SearchParams {
    pub fn build_url(&self, base_url: &str) -> String {
        let mut serializer = url::form_urlencoded::Serializer::new(String::new());

        // Fixed magic number, do not modify — this is a Minecraft launcher.
        serializer.append_pair("gameId", &MINECRAFT_GAME_ID.to_string());
        serializer.append_pair(
            "classId",
            &self.project_type.curseforge_class_id().to_string(),
        );

        let query = self.query.trim();
        if !query.is_empty() {
            serializer.append_pair("searchFilter", query);
        }

        if let Some(version) = self.game_version.as_deref().map(str::trim)
            && !version.is_empty()
        {
            serializer.append_pair("gameVersion", version);
        }

        if matches!(self.project_type, ProjectType::Mod | ProjectType::Modpack)
            && let Some(loader) = self.loader.as_deref()
            && let Some(loader_id) = mod_loader_type(loader)
        {
            serializer.append_pair("modLoaderType", &loader_id.to_string());
        }

        if let Some(category_id) = self.category_id {
            serializer.append_pair("categoryId", &category_id.to_string());
        }

        serializer.append_pair(
            "sortField",
            &self.sort_by.curseforge_sort_field().to_string(),
        );

        // Since you didn't bother setting it, I'll generously flip everything upside down for you.
        serializer.append_pair("sortOrder", "desc");

        let page_size = self.limit.clamp(1, 50);
        let index = self.offset.min(10_000_u32.saturating_sub(page_size));
        serializer.append_pair("index", &index.to_string());
        serializer.append_pair("pageSize", &page_size.to_string());

        format!(
            "{}/mods/search?{}",
            base_url.trim_end_matches('/'),
            serializer.finish()
        )
    }

    pub fn url(&self) -> String {
        self.build_url(CURSEFORGE_API_BASE_URL)
    }
}

impl From<&AssetFilterState> for SearchParams {
    fn from(state: &AssetFilterState) -> Self {
        Self {
            query: state.query.clone(),
            project_type: state.project_type,
            game_version: state.game_version.clone(),
            loader: state.loader.clone(),
            category_id: state
                .category
                .as_deref()
                .and_then(|c| c.trim().parse::<u32>().ok()),
            sort_by: state.sort_by,
            offset: state.offset,
            limit: state.limit,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pagination {
    pub index: u32,
    pub page_size: u32,
    pub result_count: u32,
    pub total_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModLogo {
    #[serde(default)]
    pub thumbnail_url: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModAuthor {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModCategory {
    pub id: u32,
    pub name: String,
    #[serde(default)]
    pub slug: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModFileIndex {
    #[serde(default)]
    pub game_version: Option<String>,
    pub file_id: u64,
    #[serde(default)]
    pub filename: String,
    #[serde(default)]
    pub release_type: u32,
    #[serde(default)]
    pub mod_loader: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModLinks {
    #[serde(default)]
    pub website_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModInfo {
    pub id: u64,
    #[serde(default)]
    pub class_id: Option<u32>,
    pub name: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub download_count: u64,
    #[serde(default)]
    pub logo: Option<ModLogo>,
    #[serde(default)]
    pub authors: Vec<ModAuthor>,
    #[serde(default)]
    pub categories: Vec<ModCategory>,
    #[serde(default)]
    pub latest_files_indexes: Vec<ModFileIndex>,
    #[serde(default)]
    pub allow_mod_distribution: Option<bool>,
    #[serde(default)]
    pub links: Option<ModLinks>,
}

impl ModInfo {
    pub fn website_url(&self) -> Option<String> {
        if let Some(url) = self
            .links
            .as_ref()
            .and_then(|l| l.website_url.as_deref())
            .map(str::trim)
            .filter(|u| !u.is_empty())
        {
            return Some(url.trim_end_matches('/').to_string());
        }

        let slug = self.slug.trim();
        if slug.is_empty() {
            return None;
        }

        let section = match ProjectType::from_curseforge_class_id(self.class_id) {
            ProjectType::Mod => "mc-mods",
            ProjectType::Modpack => "modpacks",
            ProjectType::ResourcePack => "texture-packs",
            ProjectType::Shader => "shaders",
        };

        Some(format!(
            "https://www.curseforge.com/minecraft/{section}/{slug}"
        ))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchResponse {
    #[serde(default)]
    pub data: Vec<ModInfo>,
    pub pagination: Pagination,
}

impl SearchResponse {
    pub async fn fetch(client: &reqwest::Client, params: &SearchParams) -> Result<Self> {
        Self::fetch_with_base_url(client, params, CURSEFORGE_API_BASE_URL).await
    }

    async fn fetch_with_base_url(
        client: &reqwest::Client,
        params: &SearchParams,
        base_url: &str,
    ) -> Result<Self> {
        let api_key = require_api_key()?;
        let url = params.build_url(base_url);
        let resp = client
            .get(&url)
            .header("x-api-key", &api_key)
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await?
            .error_for_status()?;
        Ok(resp.json().await?)
    }
}

impl From<ModInfo> for AssetItemData {
    fn from(m: ModInfo) -> Self {
        let website_url = m.website_url();

        let author = m
            .authors
            .into_iter()
            .next()
            .map(|a| a.name)
            .unwrap_or_default();
        let icon_url = m.logo.and_then(|l| {
            l.thumbnail_url
                .filter(|u| !u.trim().is_empty())
                .or_else(|| l.url.filter(|u| !u.trim().is_empty()))
        });

        let mut display_categories = Vec::new();

        for cat in m.categories {
            if !cat.name.is_empty() && !display_categories.contains(&cat.name) {
                display_categories.push(cat.name);
            }
        }

        let latest_version = m
            .latest_files_indexes
            .into_iter()
            .find_map(|f| f.game_version.filter(|v| !v.trim().is_empty()));

        Self {
            host: ProjectHost::CurseForge,
            project_type: ProjectType::from_curseforge_class_id(m.class_id),
            project_id: m.id.to_string(),
            title: m.name,
            author,
            description: m.summary,
            icon_url,
            downloads: m.download_count,
            display_categories,
            latest_version,
            website_url,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileHash {
    pub value: String,
    /// 1 = SHA-1, 2 = MD5
    pub algo: u32, // I'm speechless.
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDependency {
    pub mod_id: u64,
    /// 1 = EmbeddedLibrary, 2 = Optional, 3 = Required, 4 = Tool, 5 = Incompatible,  6 = Include
    pub relation_type: u32, // I'm speechless.
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModFile {
    pub id: u64,
    pub mod_id: u64,
    pub display_name: String,
    pub file_name: String,
    /// 1 = Release, 2 = Beta, 3 = Alpha
    #[serde(default)]
    pub release_type: u32, // I'm speechless.
    #[serde(default)]
    pub file_date: String,
    #[serde(default)]
    pub file_length: u64,
    #[serde(default)]
    pub download_count: u64,
    #[serde(default)]
    pub download_url: Option<String>,
    #[serde(default)]
    pub game_versions: Vec<String>,
    #[serde(default)]
    pub hashes: Vec<FileHash>,
    #[serde(default)]
    pub dependencies: Vec<FileDependency>,
    #[serde(default)]
    pub file_fingerprint: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModFilesResponse {
    #[serde(default)]
    pub data: Vec<ModFile>,
    pub pagination: Pagination,
}

pub fn parse_project_id(id: &str) -> Result<u64> {
    id.trim()
        .parse::<u64>()
        .map_err(|_| MinecraftError::CurseForgeInvalidId { id: id.to_string() })
}

impl ModFile {
    pub fn sha1(&self) -> Option<String> {
        self.hashes
            .iter()
            .find(|h| h.algo == 1 /* I will eat my hat if anyone remembers what 1 is */ && !h.value.trim().is_empty())
            .map(|h| h.value.clone())
    }

    pub fn md5(&self) -> Option<String> {
        self.hashes
            .iter()
            .find(|h| h.algo == 2 /* I will eat my hat if anyone remembers what 2 is */ && !h.value.trim().is_empty())
            .map(|h| h.value.clone())
    }

    pub fn list_url(
        base_url: &str,
        mod_id: u64,
        game_version: Option<&str>,
        loader: Option<&str>,
        index: u32,
        page_size: u32,
    ) -> String {
        let mut serializer = url::form_urlencoded::Serializer::new(String::new());

        if let Some(version) = game_version.map(str::trim)
            && !version.is_empty()
        {
            serializer.append_pair("gameVersion", version);
        }

        if let Some(loader) = loader
            && let Some(loader_id) = mod_loader_type(loader)
        {
            serializer.append_pair("modLoaderType", &loader_id.to_string());
        }

        // Yes, we have to paginate a single mod's version list. No, I don't know why either.
        let page_size = page_size.clamp(1, 50);
        let index = index.min(10_000_u32.saturating_sub(page_size));
        serializer.append_pair("index", &index.to_string());
        serializer.append_pair("pageSize", &page_size.to_string());

        format!(
            "{}/mods/{mod_id}/files?{}",
            base_url.trim_end_matches('/'),
            serializer.finish()
        )
    }

    const FILES_PAGE_SIZE: u32 = 50;
    const MAX_FILE_PAGES: u32 = 20;

    pub async fn fetch_list(
        client: &reqwest::Client,
        mod_id: u64,
        game_version: Option<&str>,
        loader: Option<&str>,
    ) -> Result<Vec<Self>> {
        Self::fetch_list_with_base_url(
            client,
            mod_id,
            game_version,
            loader,
            CURSEFORGE_API_BASE_URL,
        )
        .await
    }

    async fn fetch_list_with_base_url(
        client: &reqwest::Client,
        mod_id: u64,
        game_version: Option<&str>,
        loader: Option<&str>,
        base_url: &str,
    ) -> Result<Vec<Self>> {
        let api_key = require_api_key()?;
        let mut all_files = Vec::new();

        for index in (0..=10_000_u32.saturating_sub(Self::FILES_PAGE_SIZE))
            .step_by(Self::FILES_PAGE_SIZE as usize)
            .take(Self::MAX_FILE_PAGES as usize)
        {
            let url = Self::list_url(
                base_url,
                mod_id,
                game_version,
                loader,
                index,
                Self::FILES_PAGE_SIZE,
            );

            let resp: ModFilesResponse = client
                .get(&url)
                .header("x-api-key", &api_key)
                .header(reqwest::header::ACCEPT, "application/json")
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;

            let count = resp.data.len();
            if count == 0 {
                break;
            }

            all_files.extend(resp.data);

            if count < Self::FILES_PAGE_SIZE as usize
                || all_files.len() >= resp.pagination.total_count as usize
            {
                break;
            }
        }

        Ok(all_files)
    }
}

fn dependency_type_from_cf(code: u32) -> Option<DependencyType> {
    match code {
        1 | 6 => Some(DependencyType::Embedded),
        2 => Some(DependencyType::Optional),
        3 => Some(DependencyType::Required),
        5 => Some(DependencyType::Incompatible),
        _ => None,
    }
}

fn is_mc_version(s: &str) -> bool {
    let starts_with_digit = s.chars().next().is_some_and(|c| c.is_ascii_digit());
    if !starts_with_digit {
        return false;
    }

    if s.ends_with("-snapshot") {
        return false;
    }

    s.contains('.')
}

// Behold, peak database normalization: shoving MC versions, mod loaders, Java versions,
// and client/server flags into a single flat string array. Truly visionary.
fn split_game_versions_and_loaders(raw: Vec<String>) -> (Vec<String>, Vec<String>) {
    let mut game_versions = Vec::new();
    let mut loaders = Vec::new();

    for entry in raw {
        let trimmed = entry.trim();
        if trimmed.is_empty() {
            continue;
        }

        let lower = trimmed.to_ascii_lowercase();
        match lower.as_str() {
            "forge" | "fabric" | "quilt" | "neoforge" => {
                if !loaders.contains(&lower) {
                    loaders.push(lower);
                }
            }
            "client" | "server" => {}
            s if is_mc_version(s) => {
                let version = trimmed.to_string();
                if !game_versions.contains(&version) {
                    game_versions.push(version);
                }
            }
            _ => {}
        }
    }

    (game_versions, loaders)
}

impl From<ModFile> for AssetVersion {
    fn from(file: ModFile) -> Self {
        let sha1 = file.sha1();
        let primary_file = file
            .download_url
            .filter(|u| !u.trim().is_empty())
            .map(|url| AssetFile {
                url,
                filename: file.file_name.clone(),
                size: file.file_length,
                sha1,
                sha512: None,
            });

        let dependencies = file
            .dependencies
            .into_iter()
            .filter_map(|d| {
                Some(AssetDependency {
                    host: ProjectHost::CurseForge,
                    project_id: d.mod_id.to_string(),
                    version_id: None,
                    dependency_type: dependency_type_from_cf(d.relation_type)?,
                })
            })
            .collect();

        let (game_versions, loaders) = split_game_versions_and_loaders(file.game_versions);

        Self {
            host: ProjectHost::CurseForge,
            id: file.id.to_string(),
            project_id: file.mod_id.to_string(),
            name: file.display_name,
            version_number: file.file_name,
            release_type: ReleaseType::from_cf(file.release_type),
            game_versions,
            loaders,
            date_published: file.file_date,
            downloads: file.download_count,
            primary_file,
            dependencies,
        }
    }
}

const BATCH_CHUNK_SIZE: usize = 200;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DataResponse<T> {
    #[serde(default)]
    data: T,
}

pub async fn fetch_projects_batch(
    client: &reqwest::Client,
    mod_ids: &[u64],
) -> Result<Vec<ModInfo>> {
    fetch_projects_batch_with_base_url(client, mod_ids, CURSEFORGE_API_BASE_URL).await
}

pub(crate) async fn fetch_projects_batch_with_base_url(
    client: &reqwest::Client,
    mod_ids: &[u64],
    base_url: &str,
) -> Result<Vec<ModInfo>> {
    if mod_ids.is_empty() {
        return Ok(Vec::new());
    }

    let api_key = require_api_key()?;
    let mut unique_ids = mod_ids.to_vec();
    unique_ids.sort_unstable();
    unique_ids.dedup();

    let url = format!("{}/mods", base_url.trim_end_matches('/'));
    let mut results = Vec::with_capacity(unique_ids.len());

    for chunk in unique_ids.chunks(BATCH_CHUNK_SIZE) {
        let body = serde_json::json!({"modIds": chunk});

        let resp: DataResponse<Vec<ModInfo>> = client
            .post(&url)
            .header("x-api-key", &api_key)
            .header(reqwest::header::ACCEPT, "application/json")
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;

        results.extend(resp.data);
    }

    Ok(results)
}

pub async fn fetch_files_batch(client: &reqwest::Client, file_ids: &[u64]) -> Result<Vec<ModFile>> {
    fetch_files_batch_with_base_url(client, file_ids, CURSEFORGE_API_BASE_URL).await
}

pub(crate) async fn fetch_files_batch_with_base_url(
    client: &reqwest::Client,
    file_ids: &[u64],
    base_url: &str,
) -> Result<Vec<ModFile>> {
    if file_ids.is_empty() {
        return Ok(Vec::new());
    }

    let api_key = require_api_key()?;
    let mut unique_ids = file_ids.to_vec();
    unique_ids.sort_unstable();
    unique_ids.dedup();

    let url = format!("{}/mods/files", base_url.trim_end_matches('/'));
    let mut results = Vec::with_capacity(unique_ids.len());

    for chunk in unique_ids.chunks(BATCH_CHUNK_SIZE) {
        let body = serde_json::json!({ "fileIds": chunk });

        let resp: DataResponse<Vec<ModFile>> = client
            .post(&url)
            .header("x-api-key", &api_key)
            .header(reqwest::header::ACCEPT, "application/json")
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;

        results.extend(resp.data);
    }

    Ok(results)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FingerprintMatch {
    pub id: u64,
    pub file: ModFile,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FingerprintsData {
    #[serde(default)]
    exact_matches: Vec<FingerprintMatch>,
}

pub async fn fetch_fingerprints(
    client: &reqwest::Client,
    fingerprints: &[u32],
) -> Result<HashMap<u32, FingerprintMatch>> {
    fetch_fingerprints_with_base_url(client, fingerprints, CURSEFORGE_API_BASE_URL).await
}

pub async fn fetch_fingerprints_with_base_url(
    client: &reqwest::Client,
    fingerprints: &[u32],
    base_url: &str,
) -> Result<HashMap<u32, FingerprintMatch>> {
    if fingerprints.is_empty() {
        return Ok(HashMap::new());
    }

    let api_key = require_api_key()?;
    let mut unique = fingerprints.to_vec();
    unique.sort_unstable();
    unique.dedup();

    let url = format!(
        "{}/fingerprints/{MINECRAFT_GAME_ID}",
        base_url.trim_end_matches('/')
    );
    let mut results = HashMap::new();

    for chunk in unique.chunks(BATCH_CHUNK_SIZE) {
        let body = serde_json::json!({ "fingerprints": chunk });

        let resp: DataResponse<FingerprintsData> = client
            .post(&url)
            .header("x-api-key", &api_key)
            .header(reqwest::header::ACCEPT, "application/json")
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;

        for m in resp.data.exact_matches {
            results.insert(m.file.file_fingerprint, m);
        }
    }

    Ok(results)
}

/// Batch-queries the latest release, beta, and alpha versions for the given mod IDs.
pub async fn fetch_latest_versions(
    client: &reqwest::Client,
    mod_ids: &[u64],
    loaders: &[&str],
    game_versions: &[&str],
) -> Result<HashMap<u64, Vec<ModFile>>> {
    fetch_latest_versions_with_base_url(
        client,
        mod_ids,
        loaders,
        game_versions,
        CURSEFORGE_API_BASE_URL,
    )
    .await
}

async fn fetch_latest_versions_with_base_url(
    client: &reqwest::Client,
    mod_ids: &[u64],
    loaders: &[&str],
    game_versions: &[&str],
    base_url: &str,
) -> Result<HashMap<u64, Vec<ModFile>>> {
    if mod_ids.is_empty() {
        return Ok(HashMap::new());
    }

    let api_key = require_api_key()?;

    let mut unique: Vec<u64> = mod_ids.to_vec();
    unique.sort_unstable();
    unique.dedup();

    let has_loader_filter = loaders.iter().any(|l| !l.trim().is_empty());
    let mut loader_ids: Vec<u32> = loaders.iter().filter_map(|l| mod_loader_type(l)).collect();
    loader_ids.sort_unstable();
    loader_ids.dedup();

    if has_loader_filter && loader_ids.is_empty() {
        return Ok(HashMap::new());
    }

    let mods_url = format!("{}/mods", base_url.trim_end_matches('/'));
    let mut projects = Vec::with_capacity(unique.len());

    for chunk in unique.chunks(BATCH_CHUNK_SIZE) {
        let body = serde_json::json!({ "modIds": chunk });
        let resp: DataResponse<Vec<ModInfo>> = client
            .post(&mods_url)
            .header("x-api-key", &api_key)
            .header(reqwest::header::ACCEPT, "application/json")
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;

        projects.extend(resp.data);
    }

    let mut file_ids = Vec::new();
    for info in &projects {
        let mut best_by_channel = [None; 3]; // 0 = Release, 1 = Beta, 2 = 	Alpha

        for idx in &info.latest_files_indexes {
            let mc_ok = game_versions.is_empty()
                || idx
                    .game_version
                    .as_deref()
                    .is_some_and(|v| game_versions.contains(&v.trim()));
            let loader_ok =
                loader_ids.is_empty() || idx.mod_loader.is_some_and(|id| loader_ids.contains(&id));

            if !mc_ok || !loader_ok {
                continue;
            }

            let slot = match ReleaseType::from_cf(idx.release_type) {
                ReleaseType::Release => 0,
                ReleaseType::Beta => 1,
                ReleaseType::Alpha => 2,
            };

            // Directly use the increasing file id to determine whether it is the latest
            if best_by_channel[slot].is_none_or(|cur| idx.file_id > cur) {
                best_by_channel[slot] = Some(idx.file_id);
            }
        }

        file_ids.extend(best_by_channel.into_iter().flatten());
    }

    if file_ids.is_empty() {
        return Ok(HashMap::new());
    }
    file_ids.sort_unstable();
    file_ids.dedup();

    let files_url = format!("{}/mods/files", base_url.trim_end_matches('/'));
    let mut results: HashMap<u64, Vec<ModFile>> = HashMap::new();

    for chunk in file_ids.chunks(BATCH_CHUNK_SIZE) {
        let body = serde_json::json!({ "fileIds": chunk });
        let resp: DataResponse<Vec<ModFile>> = client
            .post(&files_url)
            .header("x-api-key", &api_key)
            .header(reqwest::header::ACCEPT, "application/json")
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;

        for file in resp.data {
            results.entry(file.mod_id).or_default().push(file);
        }
    }

    Ok(results)
}
#[cfg(test)]
mod tests {
    use super::*;
    use craftport_common::test_util::TempEnv;
    use std::collections::HashMap;

    fn sample_mod_info(id: u64, name: &str) -> ModInfo {
        ModInfo {
            id,
            class_id: Some(6),
            name: name.to_string(),
            slug: name.to_ascii_lowercase().replace(' ', "-"),
            summary: format!("Summary for {name}"),
            download_count: 1000,
            logo: Some(ModLogo {
                thumbnail_url: Some("https://media.forgecdn.net/thumb.png".to_string()),
                url: Some("https://media.forgecdn.net/full.png".to_string()),
            }),
            authors: vec![ModAuthor {
                name: "author1".to_string(),
            }],
            categories: vec![ModCategory {
                id: 406,
                name: "World Gen".to_string(),
                slug: Some("world-gen".to_string()),
            }],
            latest_files_indexes: vec![ModFileIndex {
                game_version: Some("1.21.1".to_string()),
                file_id: 100,
                filename: "mod-1.0.jar".to_string(),
                release_type: 1,
                mod_loader: Some(4),
            }],
            allow_mod_distribution: Some(true),
            links: None,
        }
    }

    fn sample_mod_file(id: u64, mod_id: u64) -> ModFile {
        ModFile {
            id,
            mod_id,
            display_name: format!("Mod File {id}"),
            file_name: format!("mod-{id}.jar"),
            release_type: 1,
            file_date: "2026-01-01T00:00:00Z".to_string(),
            file_length: 2048,
            download_count: 500,
            download_url: Some(format!("https://edge.forgecdn.net/files/{id}/mod-{id}.jar")),
            game_versions: vec!["1.21.1".to_string(), "Fabric".to_string()],
            hashes: vec![FileHash {
                value: "abcdef0123456789".to_string(),
                algo: 1,
            }],
            dependencies: Vec::new(),
            file_fingerprint: 0,
        }
    }

    #[test]
    fn test_mod_loader_type() {
        assert_eq!(mod_loader_type("forge"), Some(1));
        assert_eq!(mod_loader_type("Forge"), Some(1));
        assert_eq!(mod_loader_type("  FORGE  "), Some(1));
        assert_eq!(mod_loader_type("fabric"), Some(4));
        assert_eq!(mod_loader_type("Fabric"), Some(4));
        assert_eq!(mod_loader_type("quilt"), Some(5));
        assert_eq!(mod_loader_type("  Quilt\t"), Some(5));
        assert_eq!(mod_loader_type("neoforge"), Some(6));
        assert_eq!(mod_loader_type("NeoForge"), Some(6));
        assert_eq!(mod_loader_type("vanilla"), None);
        assert_eq!(mod_loader_type(""), None);
    }

    #[test]
    fn test_parse_project_id() {
        assert_eq!(parse_project_id("238222").expect("valid id"), 238_222);
        assert_eq!(
            parse_project_id("  394468 \n").expect("trimmed valid id"),
            394_468
        );

        for invalid in ["", "   ", "abc", "-1", "12.34", "99999999999999999999999"] {
            let err = parse_project_id(invalid).expect_err("invalid id should fail");
            assert!(matches!(
                err,
                MinecraftError::CurseForgeInvalidId { ref id } if id == invalid
            ));
        }
    }

    #[test]
    fn test_search_params_build_url_and_from_filter_state() {
        let minimal_state = AssetFilterState {
            host: ProjectHost::CurseForge,
            project_type: ProjectType::Mod,
            query: "   ".to_string(),
            game_version: Some("   ".to_string()),
            loader: None,
            category: Some("not-a-number".to_string()),
            sort_by: SearchIndex::Relevance,
            offset: 0,
            limit: 0,
        };
        let minimal = SearchParams::from(&minimal_state);
        assert_eq!(minimal.category_id, None);

        let minimal_url = minimal.build_url("https://api.curseforge.com/v1/");
        assert!(minimal_url.starts_with("https://api.curseforge.com/v1/mods/search?"));
        let parsed_minimal = url::Url::parse(&minimal_url).expect("parse minimal url");
        let minimal_pairs: HashMap<String, String> =
            parsed_minimal.query_pairs().into_owned().collect();
        assert_eq!(minimal_pairs.get("gameId").map(String::as_str), Some("432"));
        assert_eq!(minimal_pairs.get("classId").map(String::as_str), Some("6"));
        assert!(!minimal_pairs.contains_key("searchFilter"));
        assert!(!minimal_pairs.contains_key("gameVersion"));
        assert!(!minimal_pairs.contains_key("modLoaderType"));
        assert!(!minimal_pairs.contains_key("categoryId"));
        assert_eq!(
            minimal_pairs.get("sortField").map(String::as_str),
            Some("1")
        );
        assert_eq!(
            minimal_pairs.get("sortOrder").map(String::as_str),
            Some("desc")
        );
        assert_eq!(minimal_pairs.get("index").map(String::as_str), Some("0"));
        // limit == 0 is clamped to 1
        assert_eq!(minimal_pairs.get("pageSize").map(String::as_str), Some("1"));

        let full_state = AssetFilterState {
            host: ProjectHost::CurseForge,
            project_type: ProjectType::Modpack,
            query: "  Create & Magic  ".to_string(),
            game_version: Some(" 1.20.1 ".to_string()),
            loader: Some("NeoForge".to_string()),
            category: Some(" 4475 ".to_string()),
            sort_by: SearchIndex::Downloads,
            offset: 12_000,
            limit: 100,
        };
        let full = SearchParams::from(&full_state);
        assert_eq!(full.category_id, Some(4475));

        let full_url = full.url();
        assert!(full_url.starts_with("https://api.curseforge.com/v1/mods/search?"));
        let parsed_full = url::Url::parse(&full_url).expect("parse full url");
        let full_pairs: HashMap<String, String> = parsed_full.query_pairs().into_owned().collect();
        assert_eq!(full_pairs.get("classId").map(String::as_str), Some("4471"));
        assert_eq!(
            full_pairs.get("searchFilter").map(String::as_str),
            Some("Create & Magic")
        );
        assert_eq!(
            full_pairs.get("gameVersion").map(String::as_str),
            Some("1.20.1")
        );
        assert_eq!(
            full_pairs.get("modLoaderType").map(String::as_str),
            Some("6")
        );
        assert_eq!(
            full_pairs.get("categoryId").map(String::as_str),
            Some("4475")
        );
        assert_eq!(full_pairs.get("sortField").map(String::as_str), Some("6"));
        // limit clamped to 50 and offset clamped to 10_000 - 50 = 9950
        assert_eq!(full_pairs.get("pageSize").map(String::as_str), Some("50"));
        assert_eq!(full_pairs.get("index").map(String::as_str), Some("9950"));

        // ResourcePack and Shader must not append modLoaderType even when loader is provided
        for non_loader_type in [ProjectType::ResourcePack, ProjectType::Shader] {
            let params = SearchParams {
                query: String::new(),
                project_type: non_loader_type,
                game_version: None,
                loader: Some("fabric".to_string()),
                category_id: None,
                sort_by: SearchIndex::Updated,
                offset: 0,
                limit: 20,
            };
            let parsed = url::Url::parse(&params.url()).expect("parse non-loader url");
            let pairs: HashMap<String, String> = parsed.query_pairs().into_owned().collect();
            assert!(!pairs.contains_key("modLoaderType"));
            assert_eq!(
                pairs.get("classId").map(String::as_str),
                Some(non_loader_type.curseforge_class_id().to_string().as_str())
            );
        }
    }

    #[test]
    fn test_search_response_deserialization_and_mod_info_to_asset_item_data() {
        let json = r#"{
            "data": [
                {
                    "id": 238222,
                    "classId": 6,
                    "name": "Just Enough Items (JEI)",
                    "slug": "jei",
                    "summary": "View Items and Recipes",
                    "downloadCount": 350000000,
                    "logo": {
                        "thumbnailUrl": "  ",
                        "url": "https://media.forgecdn.net/jei.png"
                    },
                    "authors": [
                        { "name": "mezz" },
                        { "name": "coauthor" }
                    ],
                    "categories": [
                        { "id": 421, "name": "API and Library", "slug": "library-api" },
                        { "id": 422, "name": "" },
                        { "id": 423, "name": "API and Library" },
                        { "id": 424, "name": "Map and Information" }
                    ],
                    "latestFilesIndexes": [
                        { "gameVersion": "  ", "fileId": 1 },
                        { "gameVersion": "1.21.1", "fileId": 2, "filename": "jei.jar", "releaseType": 1, "modLoader": 6 }
                    ],
                    "allowModDistribution": true
                },
                {
                    "id": 999999,
                    "classId": 6552,
                    "name": "Minimal Shader"
                }
            ],
            "pagination": {
                "index": 0,
                "pageSize": 20,
                "resultCount": 2,
                "totalCount": 2
            }
        }"#;

        let resp: SearchResponse =
            serde_json::from_str(json).expect("deserialize CurseForge SearchResponse");
        assert_eq!(resp.pagination.total_count, 2);
        assert_eq!(resp.data.len(), 2);

        let first = AssetItemData::from(resp.data[0].clone());
        assert_eq!(first.host, ProjectHost::CurseForge);
        assert_eq!(first.project_type, ProjectType::Mod);
        assert_eq!(first.project_id, "238222");
        assert_eq!(first.title, "Just Enough Items (JEI)");
        assert_eq!(first.author, "mezz");
        assert_eq!(first.description, "View Items and Recipes");
        // Blank thumbnail_url falls back to logo.url
        assert_eq!(
            first.icon_url.as_deref(),
            Some("https://media.forgecdn.net/jei.png")
        );
        assert_eq!(first.downloads, 350_000_000);
        assert_eq!(
            first.display_categories,
            vec![
                "API and Library".to_string(),
                "Map and Information".to_string()
            ]
        );
        assert_eq!(first.latest_version.as_deref(), Some("1.21.1"));

        let minimal = AssetItemData::from(resp.data[1].clone());
        assert_eq!(minimal.host, ProjectHost::CurseForge);
        assert_eq!(minimal.project_type, ProjectType::Shader);
        assert_eq!(minimal.project_id, "999999");
        assert_eq!(minimal.author, "");
        assert_eq!(minimal.description, "");
        assert_eq!(minimal.icon_url, None);
        assert_eq!(minimal.downloads, 0);
        assert!(minimal.display_categories.is_empty());
        assert_eq!(minimal.latest_version, None);
    }

    #[test]
    fn test_mod_file_sha1_list_url_and_conversion_to_asset_version() {
        let json = r#"{
            "data": [
                {
                    "id": 555001,
                    "modId": 238222,
                    "displayName": "jei-1.21.1-neoforge-19.0.0.jar",
                    "fileName": "jei-19.0.0.jar",
                    "releaseType": 2,
                    "fileDate": "2026-02-01T12:00:00Z",
                    "fileLength": 123456,
                    "downloadCount": 4200,
                    "downloadUrl": "https://edge.forgecdn.net/files/555/1/jei-19.0.0.jar",
                    "gameVersions": [
                        "1.21.1",
                        "1.21.1",
                        "1.21.2-Snapshot",
                        "24w14a",
                        "Java 21",
                        "Client",
                        "Server",
                        "NeoForge",
                        "neoforge",
                        "Fabric",
                        "  "
                    ],
                    "hashes": [
                        { "value": "md5value", "algo": 2 },
                        { "value": "   ", "algo": 1 },
                        { "value": "deadbeef1234567890", "algo": 1 }
                    ],
                    "dependencies": [
                        { "modId": 10, "relationType": 1 },
                        { "modId": 20, "relationType": 2 },
                        { "modId": 30, "relationType": 3 },
                        { "modId": 40, "relationType": 4 },
                        { "modId": 50, "relationType": 5 },
                        { "modId": 60, "relationType": 6 },
                        { "modId": 70, "relationType": 99 }
                    ]
                },
                {
                    "id": 555002,
                    "modId": 238222,
                    "displayName": "Restricted Alpha",
                    "fileName": "restricted.jar",
                    "releaseType": 3,
                    "downloadUrl": "   ",
                    "hashes": [
                        { "value": "onlymd5", "algo": 2 }
                    ]
                }
            ],
            "pagination": {
                "index": 0,
                "pageSize": 50,
                "resultCount": 2,
                "totalCount": 2
            }
        }"#;

        let resp: ModFilesResponse =
            serde_json::from_str(json).expect("deserialize ModFilesResponse");
        assert_eq!(resp.data.len(), 2);

        let file1 = resp.data[0].clone();
        assert_eq!(file1.sha1().as_deref(), Some("deadbeef1234567890"));

        let version1 = AssetVersion::from(file1);
        assert_eq!(version1.host, ProjectHost::CurseForge);
        assert_eq!(version1.id, "555001");
        assert_eq!(version1.project_id, "238222");
        assert_eq!(version1.name, "jei-1.21.1-neoforge-19.0.0.jar");
        assert_eq!(version1.version_number, "jei-19.0.0.jar");
        assert_eq!(version1.release_type, ReleaseType::Beta);
        assert_eq!(version1.game_versions, vec!["1.21.1".to_string()]);
        assert_eq!(
            version1.loaders,
            vec!["neoforge".to_string(), "fabric".to_string()]
        );
        assert_eq!(version1.date_published, "2026-02-01T12:00:00Z");
        assert_eq!(version1.downloads, 4200);
        assert_eq!(
            version1.primary_file,
            Some(AssetFile {
                url: "https://edge.forgecdn.net/files/555/1/jei-19.0.0.jar".to_string(),
                filename: "jei-19.0.0.jar".to_string(),
                size: 123_456,
                sha1: Some("deadbeef1234567890".to_string()),
                sha512: None,
            })
        );
        assert_eq!(
            version1.dependencies,
            vec![
                AssetDependency {
                    host: ProjectHost::CurseForge,
                    project_id: "10".to_string(),
                    version_id: None,
                    dependency_type: DependencyType::Embedded,
                },
                AssetDependency {
                    host: ProjectHost::CurseForge,
                    project_id: "20".to_string(),
                    version_id: None,
                    dependency_type: DependencyType::Optional,
                },
                AssetDependency {
                    host: ProjectHost::CurseForge,
                    project_id: "30".to_string(),
                    version_id: None,
                    dependency_type: DependencyType::Required,
                },
                AssetDependency {
                    host: ProjectHost::CurseForge,
                    project_id: "50".to_string(),
                    version_id: None,
                    dependency_type: DependencyType::Incompatible,
                },
                AssetDependency {
                    host: ProjectHost::CurseForge,
                    project_id: "60".to_string(),
                    version_id: None,
                    dependency_type: DependencyType::Embedded,
                },
            ]
        );

        let file2 = resp.data[1].clone();
        assert_eq!(file2.sha1(), None);
        let version2 = AssetVersion::from(file2);
        assert_eq!(version2.release_type, ReleaseType::Alpha);
        assert_eq!(version2.primary_file, None);

        // Verify list_url query generation and pagination clamping
        let url = ModFile::list_url(
            "https://api.curseforge.com/v1/",
            238_222,
            Some(" 1.21.1 "),
            Some("Fabric"),
            15_000,
            200,
        );
        assert!(url.starts_with("https://api.curseforge.com/v1/mods/238222/files?"));
        let parsed = url::Url::parse(&url).expect("parse list_url");
        let pairs: HashMap<String, String> = parsed.query_pairs().into_owned().collect();
        assert_eq!(pairs.get("gameVersion").map(String::as_str), Some("1.21.1"));
        assert_eq!(pairs.get("modLoaderType").map(String::as_str), Some("4"));
        assert_eq!(pairs.get("pageSize").map(String::as_str), Some("50"));
        assert_eq!(pairs.get("index").map(String::as_str), Some("9950"));

        let bare_url = ModFile::list_url(
            "https://api.curseforge.com/v1",
            42,
            Some("  "),
            Some("unknown"),
            0,
            0,
        );
        let parsed_bare = url::Url::parse(&bare_url).expect("parse bare list_url");
        let bare_pairs: HashMap<String, String> = parsed_bare.query_pairs().into_owned().collect();
        assert!(!bare_pairs.contains_key("gameVersion"));
        assert!(!bare_pairs.contains_key("modLoaderType"));
        assert_eq!(bare_pairs.get("pageSize").map(String::as_str), Some("1"));
        assert_eq!(bare_pairs.get("index").map(String::as_str), Some("0"));
    }

    #[tokio::test]
    async fn test_search_response_fetch() {
        use tokio::io::AsyncWriteExt;
        use tokio::net::TcpListener;

        let mut env = TempEnv::lock().await;
        let client = no_proxy_client();

        let params = SearchParams {
            query: "sodium".to_string(),
            project_type: ProjectType::Mod,
            game_version: Some("1.21.1".to_string()),
            loader: Some("fabric".to_string()),
            category_id: None,
            sort_by: SearchIndex::Downloads,
            offset: 0,
            limit: 20,
        };

        if CURSEFORGE_API_KEY
            .filter(|k| !k.trim().is_empty())
            .is_none()
        {
            env.remove("CURSEFORGE_API_KEY");
            let err = SearchResponse::fetch_with_base_url(&client, &params, "http://127.0.0.1:1")
                .await
                .expect_err("should fail without api key");
            assert!(matches!(err, MinecraftError::CurseForgeApiKeyMissing));
        }

        env.set("CURSEFORGE_API_KEY", "test-search-key");
        let expected = SearchResponse {
            data: vec![sample_mod_info(394_468, "Sodium")],
            pagination: Pagination {
                index: 0,
                page_size: 20,
                result_count: 1,
                total_count: 1,
            },
        };

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock cf search server");
        let addr = listener.local_addr().expect("get local addr");
        let payload = serde_json::to_vec(&expected).expect("serialize mock cf search response");

        let server = tokio::spawn(async move {
            // 1. First request returns 200 OK with SearchResponse JSON.
            let (mut stream, _) = listener.accept().await.expect("accept first request");
            let (req_line, headers, _body) = read_http_request(&mut stream).await;
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload.len()
            );
            stream
                .write_all(header.as_bytes())
                .await
                .expect("write response header");
            stream
                .write_all(&payload)
                .await
                .expect("write response body");
            stream.flush().await.expect("flush response");

            // 2. Second request returns HTTP 500.
            let (mut err_stream, _) = listener.accept().await.expect("accept second request");
            let _ = read_http_request(&mut err_stream).await;
            err_stream
                .write_all(
                    b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await
                .expect("write 500 response");
            err_stream.flush().await.expect("flush 500 response");

            (req_line, headers)
        });

        let base_url = format!("http://{addr}/v1");
        let loaded = SearchResponse::fetch_with_base_url(&client, &params, &base_url)
            .await
            .expect("should fetch SearchResponse from mock server");
        assert_eq!(loaded, expected);

        let err = SearchResponse::fetch_with_base_url(&client, &params, &base_url)
            .await
            .expect_err("500 response should return Http error");
        assert!(matches!(err, MinecraftError::Http(_)));

        let (req_line, headers) = server.await.expect("join mock server");
        assert!(req_line.starts_with("GET /v1/mods/search?"));
        assert!(req_line.contains("searchFilter=sodium"));
        assert_eq!(
            headers
                .iter()
                .find(|(k, _)| k == "x-api-key")
                .map(|(_, v)| v.as_str()),
            Some("test-search-key")
        );
        assert_eq!(
            headers
                .iter()
                .find(|(k, _)| k == "accept")
                .map(|(_, v)| v.as_str()),
            Some("application/json")
        );
    }

    #[tokio::test]
    async fn test_mod_file_fetch_list_pagination() {
        use tokio::io::AsyncWriteExt;
        use tokio::net::TcpListener;

        let mut env = TempEnv::lock().await;
        let client = no_proxy_client();
        let mod_id = 238_222_u64;

        if CURSEFORGE_API_KEY
            .filter(|k| !k.trim().is_empty())
            .is_none()
        {
            env.remove("CURSEFORGE_API_KEY");
            let err = ModFile::fetch_list_with_base_url(
                &client,
                mod_id,
                Some("1.21.1"),
                Some("fabric"),
                "http://127.0.0.1:1",
            )
            .await
            .expect_err("should fail without api key");
            assert!(matches!(err, MinecraftError::CurseForgeApiKeyMissing));
        }

        env.set("CURSEFORGE_API_KEY", "test-key");

        // Serve two pages: page 0 with 50 files, page 1 with 15 files (total 65),
        // plus an empty first page for empty_mod_id.
        let page0 = ModFilesResponse {
            data: (1..=50).map(|id| sample_mod_file(id, mod_id)).collect(),
            pagination: Pagination {
                index: 0,
                page_size: 50,
                result_count: 50,
                total_count: 65,
            },
        };
        let page1 = ModFilesResponse {
            data: (51..=65).map(|id| sample_mod_file(id, mod_id)).collect(),
            pagination: Pagination {
                index: 50,
                page_size: 50,
                result_count: 15,
                total_count: 65,
            },
        };
        let empty_resp = ModFilesResponse {
            data: Vec::new(),
            pagination: Pagination {
                index: 0,
                page_size: 50,
                result_count: 0,
                total_count: 0,
            },
        };

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock curseforge server");
        let addr = listener.local_addr().expect("get local addr");

        let payloads = [
            serde_json::to_string(&page0).expect("serialize page0"),
            serde_json::to_string(&page1).expect("serialize page1"),
            serde_json::to_string(&empty_resp).expect("serialize empty page"),
        ];

        let server = tokio::spawn(async move {
            let mut captured = Vec::new();
            for payload in payloads {
                let (mut stream, _) = listener.accept().await.expect("accept conn");
                let (req_line, headers, _) = read_http_request(&mut stream).await;
                captured.push((req_line, headers));
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    payload.len(),
                    payload
                );
                stream
                    .write_all(resp.as_bytes())
                    .await
                    .expect("write mock page response");
            }
            captured
        });

        let base_url = format!("http://{addr}/v1");
        let all = ModFile::fetch_list_with_base_url(
            &client,
            mod_id,
            Some("1.21.1"),
            Some("fabric"),
            &base_url,
        )
        .await
        .expect("should fetch paginated files from mock server");
        assert_eq!(all.len(), 65);
        assert_eq!(all.first().map(|f| f.id), Some(1));
        assert_eq!(all.last().map(|f| f.id), Some(65));

        let empty_mod_id = 777_u64;
        let empty_loaded =
            ModFile::fetch_list_with_base_url(&client, empty_mod_id, None, None, &base_url)
                .await
                .expect("empty page should return empty Vec");
        assert!(empty_loaded.is_empty());

        let captured = server.await.expect("join mock server");
        assert_eq!(captured.len(), 3);

        for (req_idx, (req_line, headers)) in captured.iter().enumerate() {
            let api_key = headers
                .iter()
                .find(|(k, _)| k == "x-api-key")
                .map(|(_, v)| v.as_str());
            let accept = headers
                .iter()
                .find(|(k, _)| k == "accept")
                .map(|(_, v)| v.as_str());
            assert_eq!(api_key, Some("test-key"));
            assert_eq!(accept, Some("application/json"));

            assert!(
                req_line.starts_with("GET "),
                "expected GET request, got: {req_line}"
            );
            let target = req_line.split_whitespace().nth(1).expect("request target");
            let parsed = url::Url::parse(&format!("http://localhost{target}")).expect("parse url");
            let pairs: HashMap<String, String> = parsed.query_pairs().into_owned().collect();

            match req_idx {
                0 => {
                    assert_eq!(parsed.path(), "/v1/mods/238222/files");
                    assert_eq!(pairs.get("gameVersion").map(String::as_str), Some("1.21.1"));
                    assert_eq!(pairs.get("modLoaderType").map(String::as_str), Some("4"));
                    assert_eq!(pairs.get("index").map(String::as_str), Some("0"));
                    assert_eq!(pairs.get("pageSize").map(String::as_str), Some("50"));
                }
                1 => {
                    assert_eq!(parsed.path(), "/v1/mods/238222/files");
                    assert_eq!(pairs.get("index").map(String::as_str), Some("50"));
                    assert_eq!(pairs.get("pageSize").map(String::as_str), Some("50"));
                }
                2 => {
                    assert_eq!(parsed.path(), "/v1/mods/777/files");
                    assert!(!pairs.contains_key("gameVersion"));
                    assert!(!pairs.contains_key("modLoaderType"));
                    assert_eq!(pairs.get("index").map(String::as_str), Some("0"));
                }
                _ => unreachable!(),
            }
        }

        // Non-2xx HTTP status on the first page propagates Http error.
        let err_listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind error server");
        let err_addr = err_listener.local_addr().expect("get error addr");
        let page0_payload = serde_json::to_string(&page0).expect("serialize page0");
        let err_server = tokio::spawn(async move {
            // Request 1: immediate 503 on first page.
            let (mut stream, _) = err_listener.accept().await.expect("accept 503 conn");
            let _ = read_http_request(&mut stream).await;
            let resp = "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            stream
                .write_all(resp.as_bytes())
                .await
                .expect("write 503 response");

            // Request 2 & 3: page 0 succeeds (50 of 65), page 1 fails with 500.
            let (mut stream, _) = err_listener.accept().await.expect("accept page0 conn");
            let _ = read_http_request(&mut stream).await;
            let ok_resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                page0_payload.len(),
                page0_payload
            );
            stream
                .write_all(ok_resp.as_bytes())
                .await
                .expect("write page0 response");

            let (mut stream, _) = err_listener.accept().await.expect("accept page1 500 conn");
            let _ = read_http_request(&mut stream).await;
            let err_resp = "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            stream
                .write_all(err_resp.as_bytes())
                .await
                .expect("write 500 response");
        });

        let err_base_url = format!("http://{err_addr}/v1");
        let err = ModFile::fetch_list_with_base_url(&client, mod_id, None, None, &err_base_url)
            .await
            .expect_err("503 response should fail");
        assert!(matches!(err, MinecraftError::Http(_)));

        // Non-2xx HTTP status mid-pagination propagates Http error.
        let mid_err = ModFile::fetch_list_with_base_url(&client, mod_id, None, None, &err_base_url)
            .await
            .expect_err("500 response on second page should fail");
        assert!(matches!(mid_err, MinecraftError::Http(_)));
        err_server.await.expect("join error server");
    }

    #[tokio::test]
    async fn test_fetch_projects_batch() {
        use tokio::io::AsyncWriteExt;
        use tokio::net::TcpListener;

        let mut env = TempEnv::lock().await;
        let client = no_proxy_client();

        // Empty input returns empty Vec immediately even without an API key
        env.remove("CURSEFORGE_API_KEY");
        let empty = fetch_projects_batch(&client, &[])
            .await
            .expect("empty slice should succeed");
        assert!(empty.is_empty());

        if CURSEFORGE_API_KEY
            .filter(|k| !k.trim().is_empty())
            .is_none()
        {
            let err = fetch_projects_batch_with_base_url(&client, &[1], "http://127.0.0.1:1")
                .await
                .expect_err("non-empty batch without key should fail");
            assert!(matches!(err, MinecraftError::CurseForgeApiKeyMissing));
        }

        env.set("CURSEFORGE_API_KEY", "test-key");

        // Build 205 unique IDs (plus duplicates and unsorted order) to verify sort, dedup, and 200-item chunking
        let mut input_ids: Vec<u64> = (1..=205).rev().collect();
        input_ids.push(1);
        input_ids.push(205);

        let chunk1: Vec<u64> = (1..=200).collect();
        let chunk2: Vec<u64> = (201..=205).collect();

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock curseforge server");
        let addr = listener.local_addr().expect("get local addr");

        let payloads = [
            serde_json::to_string(&DataResponse {
                data: vec![sample_mod_info(1, "ChunkOneMod")],
            })
            .expect("serialize chunk1"),
            serde_json::to_string(&DataResponse {
                data: vec![sample_mod_info(205, "ChunkTwoMod")],
            })
            .expect("serialize chunk2"),
        ];

        let server = tokio::spawn(async move {
            let mut captured = Vec::new();
            for payload in payloads {
                let (mut stream, _) = listener.accept().await.expect("accept conn");
                let (req_line, headers, body) = read_http_request(&mut stream).await;
                let parsed: serde_json::Value =
                    serde_json::from_slice(&body).expect("parse request json");
                captured.push((req_line, headers, parsed));

                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    payload.len(),
                    payload
                );
                stream
                    .write_all(resp.as_bytes())
                    .await
                    .expect("write mock batch response");
            }
            captured
        });

        // Trailing slash in base_url should be normalized without producing "//mods".
        let base_url = format!("http://{addr}/v1/");
        let mods = fetch_projects_batch_with_base_url(&client, &input_ids, &base_url)
            .await
            .expect("should fetch chunked mods batch from mock server");

        let captured = server.await.expect("join mock server");
        assert_eq!(captured.len(), 2);
        assert_eq!(captured[0].0, "POST /v1/mods HTTP/1.1");
        assert_eq!(captured[0].2, serde_json::json!({ "modIds": chunk1 }));
        assert_eq!(captured[1].0, "POST /v1/mods HTTP/1.1");
        assert_eq!(captured[1].2, serde_json::json!({ "modIds": chunk2 }));
        for (_, headers, _) in &captured {
            assert_eq!(
                headers
                    .iter()
                    .find(|(k, _)| k == "x-api-key")
                    .map(|(_, v)| v.as_str()),
                Some("test-key")
            );
            assert_eq!(
                headers
                    .iter()
                    .find(|(k, _)| k == "accept")
                    .map(|(_, v)| v.as_str()),
                Some("application/json")
            );
        }

        let ids: Vec<u64> = mods.iter().map(|m| m.id).collect();
        assert_eq!(ids, vec![1, 205]);

        // Non-2xx HTTP status propagates Http error.
        let err_listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind error server");
        let err_addr = err_listener.local_addr().expect("get error addr");
        let err_server = tokio::spawn(async move {
            let (mut stream, _) = err_listener.accept().await.expect("accept error conn");
            let _ = read_http_request(&mut stream).await;
            let resp = "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            stream
                .write_all(resp.as_bytes())
                .await
                .expect("write 502 response");
        });

        let err =
            fetch_projects_batch_with_base_url(&client, &[1], &format!("http://{err_addr}/v1"))
                .await
                .expect_err("502 response should fail");
        assert!(matches!(err, MinecraftError::Http(_)));
        err_server.await.expect("join error server");
    }

    #[tokio::test]
    async fn test_fetch_files_batch() {
        use tokio::io::AsyncWriteExt;
        use tokio::net::TcpListener;

        let mut env = TempEnv::lock().await;
        let client = no_proxy_client();

        // Empty input returns empty Vec immediately even without an API key
        env.remove("CURSEFORGE_API_KEY");
        let empty = fetch_files_batch(&client, &[])
            .await
            .expect("empty slice should succeed");
        assert!(empty.is_empty());

        if CURSEFORGE_API_KEY
            .filter(|k| !k.trim().is_empty())
            .is_none()
        {
            let err = fetch_files_batch_with_base_url(&client, &[10], "http://127.0.0.1:1")
                .await
                .expect_err("non-empty batch without key should fail");
            assert!(matches!(err, MinecraftError::CurseForgeApiKeyMissing));
        }

        env.set("CURSEFORGE_API_KEY", "test-key");

        let mut input_ids: Vec<u64> = (1001..=1203).rev().collect();
        input_ids.push(1001);
        input_ids.push(1203);

        let chunk1: Vec<u64> = (1001..=1200).collect();
        let chunk2: Vec<u64> = (1201..=1203).collect();

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock curseforge server");
        let addr = listener.local_addr().expect("get local addr");

        let payloads = [
            serde_json::to_string(&DataResponse {
                data: vec![sample_mod_file(1001, 238_222)],
            })
            .expect("serialize chunk1"),
            serde_json::to_string(&DataResponse {
                data: vec![sample_mod_file(1203, 238_222)],
            })
            .expect("serialize chunk2"),
        ];

        let server = tokio::spawn(async move {
            let mut captured = Vec::new();
            for payload in payloads {
                let (mut stream, _) = listener.accept().await.expect("accept conn");
                let (req_line, headers, body) = read_http_request(&mut stream).await;
                let parsed: serde_json::Value =
                    serde_json::from_slice(&body).expect("parse request json");
                captured.push((req_line, headers, parsed));

                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    payload.len(),
                    payload
                );
                stream
                    .write_all(resp.as_bytes())
                    .await
                    .expect("write mock files batch response");
            }
            captured
        });

        // Trailing slash in base_url should be normalized without producing "//mods/files".
        let base_url = format!("http://{addr}/v1/");
        let files = fetch_files_batch_with_base_url(&client, &input_ids, &base_url)
            .await
            .expect("should fetch chunked files batch from mock server");

        let captured = server.await.expect("join mock server");
        assert_eq!(captured.len(), 2);
        assert_eq!(captured[0].0, "POST /v1/mods/files HTTP/1.1");
        assert_eq!(captured[0].2, serde_json::json!({ "fileIds": chunk1 }));
        assert_eq!(captured[1].0, "POST /v1/mods/files HTTP/1.1");
        assert_eq!(captured[1].2, serde_json::json!({ "fileIds": chunk2 }));
        for (_, headers, _) in &captured {
            assert_eq!(
                headers
                    .iter()
                    .find(|(k, _)| k == "x-api-key")
                    .map(|(_, v)| v.as_str()),
                Some("test-key")
            );
            assert_eq!(
                headers
                    .iter()
                    .find(|(k, _)| k == "accept")
                    .map(|(_, v)| v.as_str()),
                Some("application/json")
            );
        }

        let ids: Vec<u64> = files.iter().map(|f| f.id).collect();
        assert_eq!(ids, vec![1001, 1203]);

        // Non-2xx HTTP status propagates Http error.
        let err_listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind error server");
        let err_addr = err_listener.local_addr().expect("get error addr");
        let err_server = tokio::spawn(async move {
            let (mut stream, _) = err_listener.accept().await.expect("accept error conn");
            let _ = read_http_request(&mut stream).await;
            let resp = "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            stream
                .write_all(resp.as_bytes())
                .await
                .expect("write 500 response");
        });

        let err =
            fetch_files_batch_with_base_url(&client, &[1001], &format!("http://{err_addr}/v1"))
                .await
                .expect_err("500 response should fail");
        assert!(matches!(err, MinecraftError::Http(_)));
        err_server.await.expect("join error server");
    }

    #[test]
    fn test_mod_info_website_url() {
        let mut info = sample_mod_info(560_808, "Mirabilis");
        info.slug = "mirabilis-vanilla-biome-overhaul".to_string();
        info.links = Some(ModLinks {
            website_url: Some(
                "  https://www.curseforge.com/minecraft/mc-mods/custom-link/  ".to_string(),
            ),
        });
        assert_eq!(
            info.website_url().as_deref(),
            Some("https://www.curseforge.com/minecraft/mc-mods/custom-link")
        );

        // Blank links.website_url falls back to slug + class_id section.
        info.links = Some(ModLinks {
            website_url: Some("   ".to_string()),
        });
        for (class_id, expected_section) in [
            (Some(6), "mc-mods"),
            (Some(4471), "modpacks"),
            (Some(12), "texture-packs"),
            (Some(6552), "shaders"),
            (None, "mc-mods"),
        ] {
            info.class_id = class_id;
            assert_eq!(
                info.website_url().as_deref(),
                Some(
                    format!(
                        "https://www.curseforge.com/minecraft/{expected_section}/mirabilis-vanilla-biome-overhaul"
                    )
                    .as_str()
                )
            );
        }

        // Missing links and empty slug returns None.
        info.links = None;
        info.slug = "   ".to_string();
        assert_eq!(info.website_url(), None);
    }

    #[test]
    fn test_mod_file_md5() {
        let with_both: ModFile = serde_json::from_str(
            r#"{
                "id": 1,
                "modId": 10,
                "displayName": "Mod 1",
                "fileName": "mod1.jar",
                "hashes": [
                    { "value": "sha1hash", "algo": 1 },
                    { "value": "   ", "algo": 2 },
                    { "value": "md5hashvalue", "algo": 2 }
                ]
            }"#,
        )
        .expect("deserialize ModFile with md5");
        assert_eq!(with_both.md5().as_deref(), Some("md5hashvalue"));

        let without_md5: ModFile = serde_json::from_str(
            r#"{
                "id": 2,
                "modId": 10,
                "displayName": "Mod 2",
                "fileName": "mod2.jar",
                "hashes": [
                    { "value": "sha1only", "algo": 1 },
                    { "value": "  \t ", "algo": 2 }
                ]
            }"#,
        )
        .expect("deserialize ModFile without valid md5");
        assert_eq!(without_md5.md5(), None);

        let empty_hashes: ModFile = serde_json::from_str(
            r#"{
                "id": 3,
                "modId": 10,
                "displayName": "Mod 3",
                "fileName": "mod3.jar"
            }"#,
        )
        .expect("deserialize ModFile with empty hashes");
        assert_eq!(empty_hashes.md5(), None);
    }

    #[test]
    fn test_mod_file_file_fingerprint_deserialization() {
        let with_fp: ModFile = serde_json::from_str(
            r#"{
                "id": 10,
                "modId": 20,
                "displayName": "Mod 10",
                "fileName": "mod-10.jar",
                "fileFingerprint": 3894756123
            }"#,
        )
        .expect("deserialize ModFile with fileFingerprint");
        assert_eq!(with_fp.file_fingerprint, 3_894_756_123);

        let without_fp: ModFile = serde_json::from_str(
            r#"{
                "id": 11,
                "modId": 20,
                "displayName": "Mod 11",
                "fileName": "mod-11.jar"
            }"#,
        )
        .expect("deserialize ModFile without fileFingerprint");
        assert_eq!(without_fp.file_fingerprint, 0);
    }

    async fn read_http_request(
        stream: &mut tokio::net::TcpStream,
    ) -> (String, Vec<(String, String)>, Vec<u8>) {
        use tokio::io::AsyncReadExt;

        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        let header_end = loop {
            let n = stream.read(&mut tmp).await.expect("read http headers");
            assert!(n > 0, "unexpected EOF before header end");
            buf.extend_from_slice(&tmp[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
        };

        let header_str = String::from_utf8(buf[..header_end].to_vec()).expect("utf8 headers");
        let mut lines = header_str.split("\r\n");
        let request_line = lines.next().expect("request line").to_string();

        let mut headers = Vec::new();
        let mut content_length = 0usize;
        for line in lines {
            if let Some((name, value)) = line.split_once(':') {
                let name_lower = name.trim().to_ascii_lowercase();
                let value_trimmed = value.trim().to_string();
                if name_lower == "content-length" {
                    content_length = value_trimmed.parse().expect("valid content-length");
                }
                headers.push((name_lower, value_trimmed));
            }
        }

        let mut body = buf[header_end..].to_vec();
        while body.len() < content_length {
            let n = stream.read(&mut tmp).await.expect("read http body");
            assert!(n > 0, "unexpected EOF before body end");
            body.extend_from_slice(&tmp[..n]);
        }
        body.truncate(content_length);

        (request_line, headers, body)
    }

    fn no_proxy_client() -> reqwest::Client {
        reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("create test client")
    }

    #[tokio::test]
    async fn test_fetch_fingerprints_empty_missing_key_chunking_and_errors() {
        use tokio::io::AsyncWriteExt;
        use tokio::net::TcpListener;

        let mut env = TempEnv::lock().await;
        let client = no_proxy_client();

        // Empty slice succeeds immediately without checking API key or network.
        env.remove("CURSEFORGE_API_KEY");
        let empty = fetch_fingerprints_with_base_url(&client, &[], "http://127.0.0.1:1")
            .await
            .expect("empty fingerprints should succeed");
        assert!(empty.is_empty());

        let compile_time_fallback = CURSEFORGE_API_KEY.filter(|k| !k.trim().is_empty());
        if compile_time_fallback.is_none() {
            let err = fetch_fingerprints_with_base_url(&client, &[42], "http://127.0.0.1:1")
                .await
                .expect_err("missing API key should fail for non-empty fingerprints");
            assert!(matches!(err, MinecraftError::CurseForgeApiKeyMissing));
        }

        env.set("CURSEFORGE_API_KEY", "fp-secret-key");

        // 203 unique fingerprints (with duplicates and reverse order) should sort, dedup,
        // and split into chunks of 200 + 3.
        let mut input: Vec<u32> = (1001..=1203).rev().collect();
        input.push(1001);
        input.push(1203);

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock cf server");
        let addr = listener.local_addr().expect("get local addr");

        let server = tokio::spawn(async move {
            let mut captured = Vec::new();
            for chunk_idx in 0..2 {
                let (mut stream, _) = listener.accept().await.expect("accept connection");
                let (req_line, headers, body) = read_http_request(&mut stream).await;
                let api_key = headers
                    .iter()
                    .find(|(k, _)| k == "x-api-key")
                    .map(|(_, v)| v.clone());
                let parsed_body: serde_json::Value =
                    serde_json::from_slice(&body).expect("parse request json");
                captured.push((req_line, api_key, parsed_body));

                let mut matched_file = if chunk_idx == 0 {
                    sample_mod_file(501, 238_222)
                } else {
                    sample_mod_file(502, 306_612)
                };
                matched_file.file_fingerprint = if chunk_idx == 0 { 1001 } else { 1203 };
                let mod_id = matched_file.mod_id;

                let resp_json = serde_json::json!({
                    "data": {
                        "exactMatches": [
                            {
                                "id": mod_id,
                                "file": matched_file,
                            }
                        ]
                    }
                })
                .to_string();

                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp_json.len(),
                    resp_json
                );
                stream
                    .write_all(resp.as_bytes())
                    .await
                    .expect("write mock response");
            }
            captured
        });

        let base_url = format!("http://{addr}/v1/");
        let matches = fetch_fingerprints_with_base_url(&client, &input, &base_url)
            .await
            .expect("fetch_fingerprints_with_base_url should succeed");

        let captured = server.await.expect("join mock server");
        assert_eq!(captured.len(), 2);
        assert_eq!(
            captured[0].0,
            format!("POST /v1/fingerprints/{MINECRAFT_GAME_ID} HTTP/1.1")
        );
        assert_eq!(captured[0].1.as_deref(), Some("fp-secret-key"));
        assert_eq!(
            captured[0].2,
            serde_json::json!({ "fingerprints": (1001_u32..=1200).collect::<Vec<_>>() })
        );
        assert_eq!(
            captured[1].2,
            serde_json::json!({ "fingerprints": [1201_u32, 1202, 1203] })
        );

        assert_eq!(matches.len(), 2);
        assert_eq!(
            matches.get(&1001).map(|m| (m.id, m.file.id)),
            Some((238_222, 501))
        );
        assert_eq!(
            matches.get(&1203).map(|m| (m.id, m.file.id)),
            Some((306_612, 502))
        );

        // Non-2xx HTTP response returns an error.
        let err_listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind error server");
        let err_addr = err_listener.local_addr().expect("get error addr");
        let err_server = tokio::spawn(async move {
            let (mut stream, _) = err_listener.accept().await.expect("accept error conn");
            let _ = read_http_request(&mut stream).await;
            let resp = "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            stream
                .write_all(resp.as_bytes())
                .await
                .expect("write 500 response");
        });

        let err = fetch_fingerprints_with_base_url(&client, &[999], &format!("http://{err_addr}"))
            .await
            .expect_err("500 response should return error");
        assert!(matches!(err, MinecraftError::Http(_)));
        err_server.await.expect("join error server");
    }

    #[tokio::test]
    async fn test_fetch_latest_versions_filters_channels_chunking_and_errors() {
        use tokio::io::AsyncWriteExt;
        use tokio::net::TcpListener;

        let mut env = TempEnv::lock().await;
        let client = no_proxy_client();

        // Empty mod_ids succeeds immediately without API key or network.
        env.remove("CURSEFORGE_API_KEY");
        let empty = fetch_latest_versions_with_base_url(
            &client,
            &[],
            &["fabric"],
            &["1.21.1"],
            "http://127.0.0.1:1",
        )
        .await
        .expect("empty mod_ids should succeed");
        assert!(empty.is_empty());

        if CURSEFORGE_API_KEY
            .filter(|k| !k.trim().is_empty())
            .is_none()
        {
            let err = fetch_latest_versions_with_base_url(
                &client,
                &[1],
                &["fabric"],
                &["1.21.1"],
                "http://127.0.0.1:1",
            )
            .await
            .expect_err("missing API key should fail");
            assert!(matches!(err, MinecraftError::CurseForgeApiKeyMissing));
        }

        env.set("CURSEFORGE_API_KEY", "cf-latest-key");

        // Non-empty loaders that map to no CurseForge loader IDs short-circuit cleanly.
        let unknown_loaders = fetch_latest_versions_with_base_url(
            &client,
            &[10, 20],
            &["liteloader"],
            &["1.21.1"],
            "http://127.0.0.1:1",
        )
        .await
        .expect("unknown loaders should return empty");
        assert!(unknown_loaders.is_empty());

        // 202 unique mod IDs -> /mods chunked into 200 + 2, then /mods/files fetched for matched IDs.
        let mut input_ids: Vec<u64> = (1..=202).rev().collect();
        input_ids.push(1);
        input_ids.push(202);

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock cf server");
        let addr = listener.local_addr().expect("get local addr");

        let server = tokio::spawn(async move {
            let mut captured = Vec::new();
            // 2 requests for /mods + 1 request for /mods/files
            for _ in 0..3 {
                let (mut stream, _) = listener.accept().await.expect("accept connection");
                let (req_line, headers, body) = read_http_request(&mut stream).await;
                let api_key = headers
                    .iter()
                    .find(|(k, _)| k == "x-api-key")
                    .map(|(_, v)| v.clone());
                let parsed: serde_json::Value =
                    serde_json::from_slice(&body).expect("parse request json");
                captured.push((req_line.clone(), api_key, parsed.clone()));

                let resp_json = if req_line.starts_with("POST /v1/mods ") {
                    let mod_ids = parsed["modIds"].as_array().expect("modIds array");
                    if mod_ids.len() == 200 {
                        let mut info = sample_mod_info(1, "ModOne");
                        info.latest_files_indexes = vec![
                            // Older Release for matching MC + Fabric
                            ModFileIndex {
                                game_version: Some("1.21.1".to_string()),
                                file_id: 100,
                                filename: "mod1-old.jar".to_string(),
                                release_type: 1,
                                mod_loader: Some(4),
                            },
                            // Newer Release for matching MC + Fabric -> picked (105)
                            ModFileIndex {
                                game_version: Some("1.21.1".to_string()),
                                file_id: 105,
                                filename: "mod1-rel.jar".to_string(),
                                release_type: 1,
                                mod_loader: Some(4),
                            },
                            // Beta for matching MC + Fabric -> picked (110)
                            ModFileIndex {
                                game_version: Some("1.21.1".to_string()),
                                file_id: 110,
                                filename: "mod1-beta.jar".to_string(),
                                release_type: 2,
                                mod_loader: Some(4),
                            },
                            // Wrong game version -> ignored
                            ModFileIndex {
                                game_version: Some("1.20.1".to_string()),
                                file_id: 999,
                                filename: "mod1-1201.jar".to_string(),
                                release_type: 1,
                                mod_loader: Some(4),
                            },
                            // Wrong loader (Forge = 1) -> ignored
                            ModFileIndex {
                                game_version: Some("1.21.1".to_string()),
                                file_id: 998,
                                filename: "mod1-forge.jar".to_string(),
                                release_type: 1,
                                mod_loader: Some(1),
                            },
                        ];
                        serde_json::json!({ "data": [info] }).to_string()
                    } else {
                        let mut info = sample_mod_info(202, "Mod202");
                        info.latest_files_indexes = vec![ModFileIndex {
                            game_version: Some(" 1.21.1 ".to_string()),
                            file_id: 205,
                            filename: "mod202-alpha.jar".to_string(),
                            release_type: 3,
                            mod_loader: Some(5), // Quilt
                        }];
                        serde_json::json!({ "data": [info] }).to_string()
                    }
                } else {
                    let f1 = sample_mod_file(105, 1);
                    let f2 = sample_mod_file(110, 1);
                    let f3 = sample_mod_file(205, 202);
                    serde_json::json!({ "data": [f1, f2, f3] }).to_string()
                };

                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp_json.len(),
                    resp_json
                );
                stream
                    .write_all(resp.as_bytes())
                    .await
                    .expect("write mock response");
            }
            captured
        });

        let base_url = format!("http://{addr}/v1/");
        let result = fetch_latest_versions_with_base_url(
            &client,
            &input_ids,
            &["quilt", "fabric"],
            &["1.21.1"],
            &base_url,
        )
        .await
        .expect("fetch_latest_versions_with_base_url should succeed");

        let captured = server.await.expect("join mock cf server");
        assert_eq!(captured.len(), 3);
        assert_eq!(captured[0].0, "POST /v1/mods HTTP/1.1");
        assert_eq!(captured[0].1.as_deref(), Some("cf-latest-key"));
        assert_eq!(
            captured[0].2,
            serde_json::json!({ "modIds": (1_u64..=200).collect::<Vec<_>>() })
        );
        assert_eq!(
            captured[1].2,
            serde_json::json!({ "modIds": [201_u64, 202] })
        );
        assert_eq!(captured[2].0, "POST /v1/mods/files HTTP/1.1");
        assert_eq!(
            captured[2].2,
            serde_json::json!({ "fileIds": [105_u64, 110, 205] })
        );

        assert_eq!(result.len(), 2);
        let mod1_ids: Vec<u64> = result
            .get(&1)
            .expect("mod 1 files")
            .iter()
            .map(|f| f.id)
            .collect();
        assert_eq!(mod1_ids, vec![105, 110]);
        let mod202_ids: Vec<u64> = result
            .get(&202)
            .expect("mod 202 files")
            .iter()
            .map(|f| f.id)
            .collect();
        assert_eq!(mod202_ids, vec![205]);

        // Non-2xx HTTP status propagates Http error.
        let err_listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind error server");
        let err_addr = err_listener.local_addr().expect("get error addr");
        let err_server = tokio::spawn(async move {
            let (mut stream, _) = err_listener.accept().await.expect("accept error conn");
            let _ = read_http_request(&mut stream).await;
            let resp = "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            stream
                .write_all(resp.as_bytes())
                .await
                .expect("write 502 response");
        });

        let err = fetch_latest_versions_with_base_url(
            &client,
            &[1],
            &["fabric"],
            &["1.21.1"],
            &format!("http://{err_addr}"),
        )
        .await
        .expect_err("502 response should fail");
        assert!(matches!(err, MinecraftError::Http(_)));
        err_server.await.expect("join error server");
    }
}
