// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::{
    DownloadSource, Result,
    project::{
        AssetDependency, AssetFile, AssetFilterState, AssetItemData, AssetVersion, DependencyType,
        ProjectHost, ProjectType, ReleaseType, SearchIndex,
    },
};

pub const MODRINTH_API_BASE_URL: &str = "https://api.modrinth.com/v2";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchParams {
    pub query: String,
    pub project_type: ProjectType,
    pub game_version: Option<String>,
    pub loader: Option<String>, // "fabric", "forge", "neoforge", "quilt"
    pub categories: Vec<String>,
    pub index: SearchIndex,
    pub offset: u32,
    pub limit: u32,
}

impl SearchParams {
    /// Construct a two-dimensional facets array of Modrinth, for example:
    /// [["project_type:mod"], ["versions:1.20.1"], ["categories:fabric"]]
    pub fn build_facets(&self) -> Vec<Vec<String>> {
        let mut facets = vec![vec![format!(
            "project_type:{}",
            self.project_type.as_modrinth_str()
        )]];
        if let Some(version) = &self.game_version
            && !version.is_empty()
        {
            facets.push(vec![format!("versions:{version}")]);
        }

        if let Some(loader) = &self.loader
            && !loader.is_empty()
        {
            facets.push(vec![format!("categories:{loader}")]);
        }

        for category in &self.categories {
            if !category.is_empty() {
                facets.push(vec![format!("categories:{category}")]);
            }
        }

        facets
    }

    /// Build the complete `/v2/search` request URL
    pub fn build_url(&self, base_url: &str) -> String {
        let mut serializer = url::form_urlencoded::Serializer::new(String::new());
        if !self.query.is_empty() {
            serializer.append_pair("query", &self.query);
        }

        let facets = self.build_facets();
        if let Ok(facets_json) = serde_json::to_string(&facets) {
            serializer.append_pair("facets", &facets_json);
        }

        serializer.append_pair("index", self.index.as_modrinth_str());
        serializer.append_pair("offset", &self.offset.to_string());
        serializer.append_pair("limit", &self.limit.to_string());

        let query_string = serializer.finish();
        format!("{}/search?{query_string}", base_url.trim_end_matches('/'))
    }

    pub fn url(&self) -> String {
        self.build_url(MODRINTH_API_BASE_URL)
    }
}

/// Client and server mods support enumeration
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SideSupport {
    Required,
    Optional,
    Unsupported,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    pub project_id: String,
    pub project_type: ProjectType,
    pub slug: String,
    pub author: String,
    pub title: String,
    pub description: String,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub display_categories: Vec<String>,
    #[serde(default)]
    pub versions: Vec<String>,
    pub downloads: u64,
    pub follows: u64,
    #[serde(default)]
    pub icon_url: Option<String>,
    pub date_created: String,
    pub date_modified: String,
    #[serde(default)]
    pub latest_version: Option<String>,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub client_side: SideSupport,
    #[serde(default)]
    pub server_side: SideSupport,
    #[serde(default)]
    pub gallery: Vec<String>,
    #[serde(default)]
    pub featured_gallery: Option<String>,
    #[serde(default)]
    pub color: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchResponse {
    pub hits: Vec<SearchHit>,
    pub offset: u32,
    pub limit: u32,
    pub total_hits: u32,
}

impl SearchResponse {
    pub async fn fetch(
        client: &reqwest::Client,
        params: &SearchParams,
        download_source: DownloadSource,
    ) -> Result<Self> {
        let base_url = download_source.rewrite_url(MODRINTH_API_BASE_URL);
        Self::fetch_with_base_url(client, params, &base_url).await
    }

    async fn fetch_with_base_url(
        client: &reqwest::Client,
        params: &SearchParams,
        base_url: &str,
    ) -> Result<Self> {
        let url = params.build_url(base_url);
        let resp = client.get(&url).send().await?.error_for_status()?;
        Ok(resp.json().await?)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionDependency {
    #[serde(default)]
    pub version_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub file_name: Option<String>,
    pub dependency_type: DependencyType,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileHashes {
    #[serde(default)]
    pub sha1: Option<String>,
    #[serde(default)]
    pub sha512: Option<String>,
}

/// Single downloadable file information (such as xxx.jar)
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionFile {
    pub hashes: FileHashes,
    pub url: String,
    pub filename: String,
    /// The files that really need to be placed in the game
    #[serde(default)]
    pub primary: bool,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectVersion {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub version_number: String,
    #[serde(default)]
    pub changelog: Option<String>,
    #[serde(default)]
    pub dependencies: Vec<VersionDependency>,
    #[serde(default)]
    pub game_versions: Vec<String>,
    #[serde(default)]
    pub version_type: ReleaseType,
    #[serde(default)]
    pub loaders: Vec<String>,
    #[serde(default)]
    pub featured: bool,
    pub date_published: String,
    pub downloads: u64,
    #[serde(default)]
    pub files: Vec<VersionFile>,
}

impl ProjectVersion {
    /// Get the main download file of this version (first take primary == true, otherwise fall back to the first file)
    pub fn primary_file(&self) -> Option<&VersionFile> {
        self.files
            .iter()
            .find(|f| f.primary)
            .or_else(|| self.files.first())
    }
    /// Construct the request URL of GET /v2/project/{id|slug}/version
    /// When loaders and game_versions are empty slices, no corresponding parameters are appended.
    pub fn list_url(
        base_url: &str,
        project_id_or_slug: &str,
        loaders: &[&str],
        game_versions: &[&str],
    ) -> String {
        let base = format!(
            "{}/project/{project_id_or_slug}/version",
            base_url.trim_end_matches('/')
        );

        let mut serializer = url::form_urlencoded::Serializer::new(String::new());

        let mut has_query = false;

        if !loaders.is_empty()
            && let Ok(json) = serde_json::to_string(loaders)
        {
            serializer.append_pair("loaders", &json);
            has_query = true;
        }

        if !game_versions.is_empty()
            && let Ok(json) = serde_json::to_string(game_versions)
        {
            serializer.append_pair("game_versions", &json);
            has_query = true;
        }

        if has_query {
            format!("{base}?{}", serializer.finish())
        } else {
            base
        }
    }

    /// Pull the version list of the specified project
    pub async fn fetch_list(
        client: &reqwest::Client,
        project_id_or_slug: &str,
        loaders: &[&str],
        game_versions: &[&str],
        download_source: DownloadSource,
    ) -> Result<Vec<Self>> {
        let base_url = download_source.rewrite_url(MODRINTH_API_BASE_URL);

        Self::fetch_list_with_base_url(
            client,
            project_id_or_slug,
            loaders,
            game_versions,
            &base_url,
        )
        .await
    }

    async fn fetch_list_with_base_url(
        client: &reqwest::Client,
        project_id_or_slug: &str,
        loaders: &[&str],
        game_versions: &[&str],
        base_url: &str,
    ) -> Result<Vec<Self>> {
        let url = Self::list_url(base_url, project_id_or_slug, loaders, game_versions);
        let resp = client.get(&url).send().await?.error_for_status()?;
        Ok(resp.json().await?)
    }
}

const VERSION_FILES_BATCH_SIZE: usize = 200;

pub async fn fetch_versions_by_sha1(
    client: &reqwest::Client,
    hashes: &[String],
) -> Result<HashMap<String, ProjectVersion>> {
    fetch_versions_by_sha1_with_base_url(client, hashes, MODRINTH_API_BASE_URL).await
}

pub async fn fetch_versions_by_sha1_with_base_url(
    client: &reqwest::Client,
    hashes: &[String],
    base_url: &str,
) -> Result<HashMap<String, ProjectVersion>> {
    if hashes.is_empty() {
        return Ok(HashMap::new());
    }

    let mut unique: Vec<String> = hashes
        .iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| !h.is_empty())
        .collect();
    unique.sort_unstable();
    unique.dedup();

    let url = format!("{}/version_files", base_url.trim_end_matches('/'));

    let mut results = HashMap::new();

    for chunk in unique.chunks(VERSION_FILES_BATCH_SIZE) {
        let body = serde_json::json!({
            "hashes": chunk,
            "algorithm": "sha1",
        });

        let batch: HashMap<String, ProjectVersion> = client
            .post(&url)
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;

        results.extend(batch);
    }

    Ok(results)
}

/// This is limited by the API. The latest version is returned and the ReleaseType cannot be determined.
/// For non-release, need to manually check the latest release.
pub async fn fetch_latest_versions(
    client: &reqwest::Client,
    hashes: &[String],
    loaders: &[&str],
    game_versions: &[&str],
) -> Result<HashMap<String, ProjectVersion>> {
    fetch_latest_versions_with_base_url(
        client,
        hashes,
        loaders,
        game_versions,
        MODRINTH_API_BASE_URL,
    )
    .await
}

async fn fetch_latest_versions_with_base_url(
    client: &reqwest::Client,
    hashes: &[String],
    loaders: &[&str],
    game_versions: &[&str],
    base_url: &str,
) -> Result<HashMap<String, ProjectVersion>> {
    if hashes.is_empty() {
        return Ok(HashMap::new());
    }

    let mut unique: Vec<String> = hashes
        .iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| !h.is_empty())
        .collect();
    unique.sort_unstable();
    unique.dedup();

    if unique.is_empty() {
        return Ok(HashMap::new());
    }

    let url = format!("{}/version_files/update", base_url.trim_end_matches('/'));
    let mut results = HashMap::new();

    for chunk in unique.chunks(VERSION_FILES_BATCH_SIZE) {
        let body = serde_json::json!({
          "hashes": chunk,
            "algorithm": "sha1",
            "loaders": loaders,
            "game_versions": game_versions,
        });

        let batch: HashMap<String, ProjectVersion> = client
            .post(&url)
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;

        results.extend(batch);
    }

    Ok(results)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectDetail {
    pub id: String,
    pub project_type: ProjectType,
    pub slug: String,
    pub title: String,
    pub description: String,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub icon_url: Option<String>,
    pub downloads: u64,
}

impl ProjectDetail {
    pub fn batch_url(base_url: &str, ids: &[String]) -> String {
        let mut serializer = url::form_urlencoded::Serializer::new(String::new());
        if let Ok(json) = serde_json::to_string(ids) {
            serializer.append_pair("ids", &json);
        }
        format!(
            "{}/projects?{}",
            base_url.trim_end_matches('/'),
            serializer.finish()
        )
    }

    const PROJECTS_BATCH_SIZE: usize = 100;

    pub async fn fetch_batch(
        client: &reqwest::Client,
        ids: &[String],
        download_source: DownloadSource,
    ) -> Result<Vec<Self>> {
        let base_url = download_source.rewrite_url(MODRINTH_API_BASE_URL);
        Self::fetch_batch_with_base_url(client, ids, &base_url).await
    }

    async fn fetch_batch_with_base_url(
        client: &reqwest::Client,
        ids: &[String],
        base_url: &str,
    ) -> Result<Vec<Self>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }

        let mut unique_ids: Vec<String> = ids
            .iter()
            .map(|id| id.trim().to_string())
            .filter(|id| !id.is_empty())
            .collect();
        unique_ids.sort_unstable();
        unique_ids.dedup();

        let mut results = Vec::with_capacity(unique_ids.len());
        for chunk in unique_ids.chunks(Self::PROJECTS_BATCH_SIZE) {
            let url = Self::batch_url(base_url, chunk);
            let batch: Vec<Self> = client
                .get(&url)
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            results.extend(batch);
        }

        Ok(results)
    }

    pub fn website_url(&self) -> Option<String> {
        modrinth_website_url(self.project_type, &self.slug, &self.id)
    }
}

fn modrinth_website_url(project_type: ProjectType, slug: &str, project_id: &str) -> Option<String> {
    let target = if !slug.trim().is_empty() {
        slug.trim()
    } else {
        project_id.trim()
    };

    if target.is_empty() {
        return None;
    }

    Some(format!(
        "https://modrinth.com/{}/{}",
        project_type.as_modrinth_str(),
        target
    ))
}

impl From<SearchHit> for AssetItemData {
    fn from(hit: SearchHit) -> Self {
        // If display_categories is empty, fallback to categories
        let display_categories = if hit.display_categories.is_empty() {
            hit.categories
        } else {
            hit.display_categories
        };

        let website_url = modrinth_website_url(hit.project_type, &hit.slug, &hit.project_id);

        Self {
            host: ProjectHost::Modrinth,
            project_type: hit.project_type,
            project_id: hit.project_id,
            title: hit.title,
            author: hit.author,
            description: hit.description,
            icon_url: hit.icon_url,
            downloads: hit.downloads,
            display_categories,
            latest_version: hit.latest_version,
            website_url,
        }
    }
}

/// Convert the UI's unified filtering status reference to Modrinth's SearchParams
impl From<&AssetFilterState> for SearchParams {
    fn from(state: &AssetFilterState) -> Self {
        Self {
            query: state.query.clone(),
            project_type: state.project_type,
            game_version: state.game_version.clone(),
            loader: state.loader.clone(),
            categories: state.category.iter().cloned().collect(),
            index: state.sort_by,
            offset: state.offset,
            limit: state.limit,
        }
    }
}

impl From<ProjectVersion> for AssetVersion {
    fn from(v: ProjectVersion) -> Self {
        let primary_file = v.primary_file().map(|f| AssetFile {
            url: f.url.clone(),
            filename: f.filename.clone(),
            size: f.size,
            sha1: f.hashes.sha1.clone(),
            sha512: f.hashes.sha512.clone(),
        });

        let dependencies = v
            .dependencies
            .into_iter()
            .filter_map(|d| {
                Some(AssetDependency {
                    host: ProjectHost::Modrinth,
                    project_id: d.project_id?,
                    version_id: d.version_id,
                    dependency_type: d.dependency_type,
                })
            })
            .collect();

        Self {
            host: ProjectHost::Modrinth,
            id: v.id,
            project_id: v.project_id,
            name: v.name,
            version_number: v.version_number,
            release_type: v.version_type,
            game_versions: v.game_versions,
            loaders: v.loaders,
            date_published: v.date_published,
            downloads: v.downloads,
            primary_file,
            dependencies,
        }
    }
}

impl From<ProjectDetail> for AssetItemData {
    fn from(p: ProjectDetail) -> Self {
        let website_url = modrinth_website_url(p.project_type, &p.slug, &p.id);

        Self {
            host: ProjectHost::Modrinth,
            project_type: p.project_type,
            project_id: p.id,
            title: p.title,
            author: String::new(),
            description: p.description,
            icon_url: p.icon_url,
            downloads: p.downloads,
            display_categories: p.categories,
            latest_version: None,
            website_url,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_project_type_and_search_index_properties_and_serde() {
        assert_eq!(ProjectType::default(), ProjectType::Mod);
        let project_cases = [
            (ProjectType::Mod, "mod", "\"mod\""),
            (ProjectType::Modpack, "modpack", "\"modpack\""),
            (
                ProjectType::ResourcePack,
                "resourcepack",
                "\"resourcepack\"",
            ),
            (ProjectType::Shader, "shader", "\"shader\""),
        ];
        for (variant, expected_str, expected_json) in project_cases {
            assert_eq!(variant.as_modrinth_str(), expected_str);
            let serialized = serde_json::to_string(&variant).expect("serialize ProjectType");
            assert_eq!(serialized, expected_json);
            let deserialized: ProjectType =
                serde_json::from_str(&serialized).expect("deserialize ProjectType");
            assert_eq!(deserialized, variant);
        }

        assert_eq!(SearchIndex::default(), SearchIndex::Relevance);
        let index_cases = [
            (SearchIndex::Relevance, "relevance", "\"relevance\""),
            (SearchIndex::Downloads, "downloads", "\"downloads\""),
            (SearchIndex::Follows, "follows", "\"follows\""),
            (SearchIndex::Newest, "newest", "\"newest\""),
            (SearchIndex::Updated, "updated", "\"updated\""),
        ];
        for (variant, expected_str, expected_json) in index_cases {
            assert_eq!(variant.as_modrinth_str(), expected_str);
            let serialized = serde_json::to_string(&variant).expect("serialize SearchIndex");
            assert_eq!(serialized, expected_json);
            let deserialized: SearchIndex =
                serde_json::from_str(&serialized).expect("deserialize SearchIndex");
            assert_eq!(deserialized, variant);
        }
    }

    #[test]
    fn test_enums_serde_and_defaults() {
        assert_eq!(SideSupport::default(), SideSupport::Unknown);
        for (variant, expected_json) in [
            (SideSupport::Required, "\"required\""),
            (SideSupport::Optional, "\"optional\""),
            (SideSupport::Unsupported, "\"unsupported\""),
            (SideSupport::Unknown, "\"unknown\""),
        ] {
            let serialized = serde_json::to_string(&variant).expect("serialize SideSupport");
            assert_eq!(serialized, expected_json);
            let deserialized: SideSupport =
                serde_json::from_str(&serialized).expect("deserialize SideSupport");
            assert_eq!(deserialized, variant);
        }

        assert_eq!(ReleaseType::default(), ReleaseType::Release);
        for (variant, expected_json) in [
            (ReleaseType::Release, "\"release\""),
            (ReleaseType::Beta, "\"beta\""),
            (ReleaseType::Alpha, "\"alpha\""),
        ] {
            let serialized = serde_json::to_string(&variant).expect("serialize ReleaseType");
            assert_eq!(serialized, expected_json);
            let deserialized: ReleaseType =
                serde_json::from_str(&serialized).expect("deserialize ReleaseType");
            assert_eq!(deserialized, variant);
        }

        for (variant, expected_json) in [
            (DependencyType::Required, "\"required\""),
            (DependencyType::Optional, "\"optional\""),
            (DependencyType::Incompatible, "\"incompatible\""),
            (DependencyType::Embedded, "\"embedded\""),
        ] {
            let serialized = serde_json::to_string(&variant).expect("serialize DependencyType");
            assert_eq!(serialized, expected_json);
            let deserialized: DependencyType =
                serde_json::from_str(&serialized).expect("deserialize DependencyType");
            assert_eq!(deserialized, variant);
        }
    }

    #[test]
    fn test_search_params_build_facets_and_url() {
        let minimal = SearchParams {
            query: String::new(),
            project_type: ProjectType::Mod,
            game_version: Some(String::new()),
            loader: None,
            categories: vec![String::new()],
            index: SearchIndex::Downloads,
            offset: 0,
            limit: 20,
        };
        assert_eq!(
            minimal.build_facets(),
            vec![vec!["project_type:mod".to_string()]]
        );

        let minimal_url = minimal.build_url("https://api.modrinth.com/v2/");
        assert!(minimal_url.starts_with("https://api.modrinth.com/v2/search?"));
        let parsed_minimal = url::Url::parse(&minimal_url).expect("parse minimal url");
        let minimal_pairs: std::collections::HashMap<String, String> =
            parsed_minimal.query_pairs().into_owned().collect();
        assert!(!minimal_pairs.contains_key("query"));
        assert_eq!(
            minimal_pairs.get("facets").map(String::as_str),
            Some(r#"[["project_type:mod"]]"#)
        );
        assert_eq!(
            minimal_pairs.get("index").map(String::as_str),
            Some("downloads")
        );
        assert_eq!(minimal_pairs.get("offset").map(String::as_str), Some("0"));
        assert_eq!(minimal_pairs.get("limit").map(String::as_str), Some("20"));

        let full = SearchParams {
            query: "sodium extra & more".to_string(),
            project_type: ProjectType::Shader,
            game_version: Some("1.21.1".to_string()),
            loader: Some("iris".to_string()),
            categories: vec![
                "optimization".to_string(),
                String::new(),
                "realistic".to_string(),
            ],
            index: SearchIndex::Updated,
            offset: 40,
            limit: 10,
        };
        assert_eq!(
            full.build_facets(),
            vec![
                vec!["project_type:shader".to_string()],
                vec!["versions:1.21.1".to_string()],
                vec!["categories:iris".to_string()],
                vec!["categories:optimization".to_string()],
                vec!["categories:realistic".to_string()],
            ]
        );

        let full_url = full.url();
        assert!(full_url.starts_with("https://api.modrinth.com/v2/search?"));
        assert!(full_url.contains("query=sodium+extra+%26+more"));
        let parsed_full = url::Url::parse(&full_url).expect("parse full url");
        let full_pairs: std::collections::HashMap<String, String> =
            parsed_full.query_pairs().into_owned().collect();
        assert_eq!(
            full_pairs.get("query").map(String::as_str),
            Some("sodium extra & more")
        );
        assert_eq!(
            full_pairs.get("facets").map(String::as_str),
            Some(
                r#"[["project_type:shader"],["versions:1.21.1"],["categories:iris"],["categories:optimization"],["categories:realistic"]]"#
            )
        );
        assert_eq!(full_pairs.get("index").map(String::as_str), Some("updated"));
        assert_eq!(full_pairs.get("offset").map(String::as_str), Some("40"));
        assert_eq!(full_pairs.get("limit").map(String::as_str), Some("10"));
    }

    #[tokio::test]
    async fn test_search_response_deserialization_and_fetch() {
        let sample_json = r#"{
            "hits": [
                {
                    "project_id": "AANobbMI",
                    "project_type": "mod",
                    "slug": "sodium",
                    "author": "jellysquid3",
                    "title": "Sodium",
                    "description": "Fastest rendering optimization mod",
                    "categories": ["fabric", "optimization"],
                    "display_categories": ["optimization"],
                    "versions": ["1.20.1", "1.21.1"],
                    "downloads": 45000000,
                    "follows": 120000,
                    "icon_url": "https://cdn.modrinth.com/data/AANobbMI/icon.png",
                    "date_created": "2020-07-09T03:02:55Z",
                    "date_modified": "2024-08-15T12:00:00Z",
                    "latest_version": "mc1.21.1-0.6.0",
                    "license": "LGPL-3.0-only",
                    "client_side": "required",
                    "server_side": "unsupported",
                    "gallery": ["https://cdn.modrinth.com/data/AANobbMI/gallery.png"],
                    "featured_gallery": null,
                    "color": 3845695
                },
                {
                    "project_id": "MINIMAL1",
                    "project_type": "resourcepack",
                    "slug": "minimal-pack",
                    "author": "tester",
                    "title": "Minimal Pack",
                    "description": "Minimal fields to verify serde defaults",
                    "downloads": 12,
                    "follows": 3,
                    "date_created": "2025-01-01T00:00:00Z",
                    "date_modified": "2025-01-02T00:00:00Z"
                }
            ],
            "offset": 0,
            "limit": 20,
            "total_hits": 2
        }"#;

        let response: SearchResponse =
            serde_json::from_str(sample_json).expect("deserialize SearchResponse");
        assert_eq!(response.offset, 0);
        assert_eq!(response.limit, 20);
        assert_eq!(response.total_hits, 2);
        assert_eq!(response.hits.len(), 2);

        let first = &response.hits[0];
        assert_eq!(first.project_id, "AANobbMI");
        assert_eq!(first.project_type, ProjectType::Mod);
        assert_eq!(first.slug, "sodium");
        assert_eq!(first.downloads, 45_000_000);
        assert_eq!(first.client_side, SideSupport::Required);
        assert_eq!(first.server_side, SideSupport::Unsupported);
        assert_eq!(first.color, Some(3_845_695));
        assert_eq!(first.featured_gallery, None);

        let minimal = &response.hits[1];
        assert_eq!(minimal.project_id, "MINIMAL1");
        assert_eq!(minimal.project_type, ProjectType::ResourcePack);
        assert!(minimal.categories.is_empty());
        assert!(minimal.versions.is_empty());
        assert_eq!(minimal.icon_url, None);
        assert_eq!(minimal.latest_version, None);
        assert_eq!(minimal.license, "");
        assert_eq!(minimal.client_side, SideSupport::Unknown);
        assert_eq!(minimal.server_side, SideSupport::Unknown);
        assert!(minimal.gallery.is_empty());
        assert_eq!(minimal.color, None);

        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let params = SearchParams {
            query: "sodium".to_string(),
            project_type: ProjectType::Mod,
            game_version: Some("1.20.1".to_string()),
            loader: Some("fabric".to_string()),
            categories: Vec::new(),
            index: SearchIndex::Relevance,
            offset: 0,
            limit: 20,
        };

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock modrinth server");
        let addr = listener.local_addr().expect("get local addr");
        let payload = serde_json::to_vec(&response).expect("serialize mock search response");

        let server = tokio::spawn(async move {
            // 1. First request returns 200 OK with SearchResponse JSON.
            let (mut stream, _) = listener.accept().await.expect("accept first request");
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).await.expect("read request");
            let req = String::from_utf8_lossy(&buf[..n]).into_owned();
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
            let _ = err_stream.read(&mut buf).await;
            err_stream
                .write_all(
                    b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await
                .expect("write 500 response");
            err_stream.flush().await.expect("flush 500 response");

            req
        });

        let client = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("create test client");
        let base_url = format!("http://{addr}/v2");
        let loaded = SearchResponse::fetch_with_base_url(&client, &params, &base_url)
            .await
            .expect("should fetch SearchResponse from mock server");
        assert_eq!(loaded, response);

        let err = SearchResponse::fetch_with_base_url(&client, &params, &base_url)
            .await
            .expect_err("500 response should return Http error");
        assert!(matches!(err, crate::MinecraftError::Http(_)));

        let captured_req = server.await.expect("join mock server");
        assert!(captured_req.starts_with("GET /v2/search?"));
        assert!(captured_req.contains("query=sodium"));
    }

    #[test]
    fn test_project_version_primary_file() {
        let base_version = |files: Vec<VersionFile>| ProjectVersion {
            id: "ver1".to_string(),
            project_id: "proj1".to_string(),
            name: "1.0.0".to_string(),
            version_number: "1.0.0".to_string(),
            changelog: None,
            dependencies: Vec::new(),
            game_versions: vec!["1.20.1".to_string()],
            version_type: ReleaseType::Release,
            loaders: vec!["fabric".to_string()],
            featured: true,
            date_published: "2024-01-01T00:00:00Z".to_string(),
            downloads: 100,
            files,
        };

        let empty = base_version(Vec::new());
        assert_eq!(empty.primary_file(), None);

        let sources_file = VersionFile {
            hashes: FileHashes::default(),
            url: "https://cdn.modrinth.com/mod-sources.jar".to_string(),
            filename: "mod-sources.jar".to_string(),
            primary: false,
            size: 1024,
        };
        let main_file = VersionFile {
            hashes: FileHashes {
                sha1: Some("abc".to_string()),
                sha512: None,
            },
            url: "https://cdn.modrinth.com/mod.jar".to_string(),
            filename: "mod.jar".to_string(),
            primary: true,
            size: 2048,
        };
        let secondary_marked = base_version(vec![sources_file.clone(), main_file.clone()]);
        assert_eq!(secondary_marked.primary_file(), Some(&main_file));

        let fallback_file = VersionFile {
            hashes: FileHashes::default(),
            url: "https://cdn.modrinth.com/other.jar".to_string(),
            filename: "other.jar".to_string(),
            primary: false,
            size: 512,
        };
        let none_primary = base_version(vec![sources_file.clone(), fallback_file]);
        assert_eq!(none_primary.primary_file(), Some(&sources_file));
    }

    #[test]
    fn test_project_version_list_url() {
        let no_params =
            ProjectVersion::list_url("https://api.modrinth.com/v2/", "sodium", &[], &[]);
        assert_eq!(
            no_params,
            "https://api.modrinth.com/v2/project/sodium/version"
        );

        let loaders_only =
            ProjectVersion::list_url(MODRINTH_API_BASE_URL, "AANobbMI", &["fabric", "quilt"], &[]);
        let parsed_loaders = url::Url::parse(&loaders_only).expect("parse loaders url");
        let loaders_pairs: std::collections::HashMap<String, String> =
            parsed_loaders.query_pairs().into_owned().collect();
        assert_eq!(
            loaders_pairs.get("loaders").map(String::as_str),
            Some(r#"["fabric","quilt"]"#)
        );
        assert!(!loaders_pairs.contains_key("game_versions"));

        let versions_only =
            ProjectVersion::list_url(MODRINTH_API_BASE_URL, "sodium", &[], &["1.20.1"]);
        let parsed_versions = url::Url::parse(&versions_only).expect("parse versions url");
        let versions_pairs: std::collections::HashMap<String, String> =
            parsed_versions.query_pairs().into_owned().collect();
        assert!(!versions_pairs.contains_key("loaders"));
        assert_eq!(
            versions_pairs.get("game_versions").map(String::as_str),
            Some(r#"["1.20.1"]"#)
        );

        let both = ProjectVersion::list_url(
            "https://api.modrinth.com/v2/",
            "sodium",
            &["fabric"],
            &["1.20.1", "1.21.1"],
        );
        assert!(both.starts_with("https://api.modrinth.com/v2/project/sodium/version?"));
        let parsed_both = url::Url::parse(&both).expect("parse both url");
        let both_pairs: std::collections::HashMap<String, String> =
            parsed_both.query_pairs().into_owned().collect();
        assert_eq!(
            both_pairs.get("loaders").map(String::as_str),
            Some(r#"["fabric"]"#)
        );
        assert_eq!(
            both_pairs.get("game_versions").map(String::as_str),
            Some(r#"["1.20.1","1.21.1"]"#)
        );
    }
    #[tokio::test]
    async fn test_project_version_deserialization_and_fetch_list() {
        use tokio::io::AsyncWriteExt;
        use tokio::net::TcpListener;

        let sample_json = r#"[
            {
                "id": "b4h3K9xL",
                "project_id": "AANobbMI",
                "name": "Sodium 0.5.11 for Fabric 1.20.1",
                "version_number": "mc1.20.1-0.5.11",
                "changelog": "Fixed rendering bug",
                "dependencies": [
                    {
                        "version_id": null,
                        "project_id": "P7dR8mSH",
                        "file_name": null,
                        "dependency_type": "required"
                    },
                    {
                        "version_id": "depVer1",
                        "project_id": "optProj",
                        "file_name": "optional.jar",
                        "dependency_type": "optional"
                    }
                ],
                "game_versions": ["1.20.1"],
                "version_type": "beta",
                "loaders": ["fabric", "quilt"],
                "featured": true,
                "date_published": "2024-07-02T18:10:00Z",
                "downloads": 5120300,
                "files": [
                    {
                        "hashes": {
                            "sha512": "sha512hex",
                            "sha1": "9f8e7d6c5b4a32109f8e7d6c5b4a32109f8e7d6c"
                        },
                        "url": "https://cdn.modrinth.com/data/AANobbMI/versions/b4h3K9xL/sodium.jar",
                        "filename": "sodium.jar",
                        "primary": true,
                        "size": 945120
                    }
                ]
            }
        ]"#;

        let versions: Vec<ProjectVersion> =
            serde_json::from_str(sample_json).expect("deserialize ProjectVersion list");
        assert_eq!(versions.len(), 1);
        let ver = &versions[0];
        assert_eq!(ver.id, "b4h3K9xL");
        assert_eq!(ver.project_id, "AANobbMI");
        assert_eq!(ver.version_number, "mc1.20.1-0.5.11");
        assert_eq!(ver.version_type, ReleaseType::Beta);
        assert_eq!(ver.changelog.as_deref(), Some("Fixed rendering bug"));
        assert!(ver.featured);
        assert_eq!(ver.dependencies.len(), 2);
        assert_eq!(
            ver.dependencies[0].dependency_type,
            DependencyType::Required
        );
        assert_eq!(ver.dependencies[0].project_id.as_deref(), Some("P7dR8mSH"));
        assert_eq!(ver.dependencies[0].version_id, None);
        assert_eq!(
            ver.dependencies[1].dependency_type,
            DependencyType::Optional
        );
        assert_eq!(
            ver.dependencies[1].file_name.as_deref(),
            Some("optional.jar")
        );

        let primary = ver.primary_file().expect("primary file present");
        assert_eq!(primary.filename, "sodium.jar");
        assert_eq!(
            primary.hashes.sha1.as_deref(),
            Some("9f8e7d6c5b4a32109f8e7d6c5b4a32109f8e7d6c")
        );
        assert_eq!(primary.hashes.sha512.as_deref(), Some("sha512hex"));

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock modrinth server");
        let addr = listener.local_addr().expect("get local addr");
        let resp_body = sample_json.to_string();

        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept conn");
            let (req_line, _) = read_http_request(&mut stream).await;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                resp_body.len(),
                resp_body
            );
            stream
                .write_all(resp.as_bytes())
                .await
                .expect("write mock response");
            req_line
        });

        let client = no_proxy_client();
        let base_url = format!("http://{addr}/v2");
        let loaded = ProjectVersion::fetch_list_with_base_url(
            &client,
            "AANobbMI",
            &["fabric"],
            &["1.20.1"],
            &base_url,
        )
        .await
        .expect("should fetch ProjectVersion list from mock server");

        let req_line = server.await.expect("join mock server");
        assert!(
            req_line.starts_with("GET "),
            "expected GET request, got: {req_line}"
        );
        let target = req_line
            .split_whitespace()
            .nth(1)
            .expect("request target in request line");
        let parsed = url::Url::parse(&format!("http://localhost{target}")).expect("parse url");
        assert_eq!(parsed.path(), "/v2/project/AANobbMI/version");
        let pairs: HashMap<String, String> = parsed.query_pairs().into_owned().collect();
        assert_eq!(
            pairs.get("loaders").map(String::as_str),
            Some(r#"["fabric"]"#)
        );
        assert_eq!(
            pairs.get("game_versions").map(String::as_str),
            Some(r#"["1.20.1"]"#)
        );
        assert_eq!(loaded, versions);

        // Non-2xx HTTP status propagates Http error.
        let err_listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind error server");
        let err_addr = err_listener.local_addr().expect("get error addr");
        let err_server = tokio::spawn(async move {
            let (mut stream, _) = err_listener.accept().await.expect("accept error conn");
            let _ = read_http_request(&mut stream).await;
            let resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            stream
                .write_all(resp.as_bytes())
                .await
                .expect("write 404 response");
        });

        let err = ProjectVersion::fetch_list_with_base_url(
            &client,
            "missing-project",
            &[],
            &[],
            &format!("http://{err_addr}/v2"),
        )
        .await
        .expect_err("404 response should fail");
        assert!(matches!(err, crate::MinecraftError::Http(_)));
        err_server.await.expect("join error server");
    }
    #[test]
    fn test_asset_item_data_from_search_hit() {
        let make_hit = |categories: Vec<&str>, display_categories: Vec<&str>| SearchHit {
            project_id: "AANobbMI".to_string(),
            project_type: ProjectType::Mod,
            slug: "sodium".to_string(),
            author: "jellysquid3".to_string(),
            title: "Sodium".to_string(),
            description: "Fastest rendering optimization mod".to_string(),
            categories: categories.into_iter().map(str::to_string).collect(),
            display_categories: display_categories.into_iter().map(str::to_string).collect(),
            versions: vec!["1.21.1".to_string()],
            downloads: 45_000_000,
            follows: 120_000,
            icon_url: Some("https://cdn.modrinth.com/data/AANobbMI/icon.png".to_string()),
            date_created: "2020-07-09T03:02:55Z".to_string(),
            date_modified: "2024-08-15T12:00:00Z".to_string(),
            latest_version: Some("mc1.21.1-0.6.0".to_string()),
            license: "LGPL-3.0-only".to_string(),
            client_side: SideSupport::Required,
            server_side: SideSupport::Unsupported,
            gallery: Vec::new(),
            featured_gallery: None,
            color: None,
        };

        let with_display = AssetItemData::from(make_hit(
            vec!["fabric", "optimization"],
            vec!["optimization"],
        ));
        assert_eq!(with_display.host, ProjectHost::Modrinth);
        assert_eq!(with_display.project_type, ProjectType::Mod);
        assert_eq!(with_display.project_id, "AANobbMI");
        assert_eq!(with_display.title, "Sodium");
        assert_eq!(with_display.author, "jellysquid3");
        assert_eq!(
            with_display.description,
            "Fastest rendering optimization mod"
        );
        assert_eq!(
            with_display.icon_url.as_deref(),
            Some("https://cdn.modrinth.com/data/AANobbMI/icon.png")
        );
        assert_eq!(with_display.downloads, 45_000_000);
        assert_eq!(with_display.display_categories, vec!["optimization"]);
        assert_eq!(
            with_display.latest_version.as_deref(),
            Some("mc1.21.1-0.6.0")
        );

        let fallback = AssetItemData::from(make_hit(vec!["fabric", "optimization"], Vec::new()));
        assert_eq!(fallback.display_categories, vec!["fabric", "optimization"]);
    }

    #[test]
    fn test_search_params_from_asset_filter_state() {
        let with_category = AssetFilterState {
            host: ProjectHost::Modrinth,
            project_type: ProjectType::Modpack,
            query: "create".to_string(),
            game_version: Some("1.21.1".to_string()),
            loader: Some("fabric".to_string()),
            category: Some("adventure".to_string()),
            sort_by: SearchIndex::Downloads,
            offset: 20,
            limit: 20,
        };
        let params_with_category = SearchParams::from(&with_category);
        assert_eq!(
            params_with_category,
            SearchParams {
                query: "create".to_string(),
                project_type: ProjectType::Modpack,
                game_version: Some("1.21.1".to_string()),
                loader: Some("fabric".to_string()),
                categories: vec!["adventure".to_string()],
                index: SearchIndex::Downloads,
                offset: 20,
                limit: 20,
            }
        );

        let without_category = AssetFilterState {
            category: None,
            ..with_category
        };
        let params_without_category = SearchParams::from(&without_category);
        assert!(params_without_category.categories.is_empty());
    }

    #[test]
    fn test_asset_version_from_project_version() {
        let secondary = VersionFile {
            hashes: FileHashes::default(),
            url: "https://cdn.modrinth.com/mod-sources.jar".to_string(),
            filename: "mod-sources.jar".to_string(),
            primary: false,
            size: 512,
        };
        let main = VersionFile {
            hashes: FileHashes {
                sha1: Some("deadbeef".to_string()),
                sha512: Some("cafebabe".to_string()),
            },
            url: "https://cdn.modrinth.com/mod.jar".to_string(),
            filename: "mod.jar".to_string(),
            primary: true,
            size: 2048,
        };

        let pv = ProjectVersion {
            id: "ver123".to_string(),
            project_id: "AANobbMI".to_string(),
            name: "Sodium 0.5.8".to_string(),
            version_number: "mc1.20.1-0.5.8".to_string(),
            changelog: Some("Fix bug".to_string()),
            dependencies: vec![
                VersionDependency {
                    version_id: Some("depVer".to_string()),
                    project_id: Some("P7dR8mSH".to_string()),
                    file_name: None,
                    dependency_type: DependencyType::Required,
                },
                VersionDependency {
                    version_id: None,
                    project_id: None,
                    file_name: Some("orphan.jar".to_string()),
                    dependency_type: DependencyType::Optional,
                },
            ],
            game_versions: vec!["1.20.1".to_string()],
            version_type: ReleaseType::Beta,
            loaders: vec!["fabric".to_string()],
            featured: true,
            date_published: "2024-05-01T00:00:00Z".to_string(),
            downloads: 999,
            files: vec![secondary, main],
        };

        let av = AssetVersion::from(pv);
        assert_eq!(av.host, ProjectHost::Modrinth);
        assert_eq!(av.id, "ver123");
        assert_eq!(av.project_id, "AANobbMI");
        assert_eq!(av.name, "Sodium 0.5.8");
        assert_eq!(av.version_number, "mc1.20.1-0.5.8");
        assert_eq!(av.release_type, ReleaseType::Beta);
        assert_eq!(av.game_versions, vec!["1.20.1"]);
        assert_eq!(av.loaders, vec!["fabric"]);
        assert_eq!(av.date_published, "2024-05-01T00:00:00Z");
        assert_eq!(av.downloads, 999);
        assert_eq!(
            av.primary_file,
            Some(AssetFile {
                url: "https://cdn.modrinth.com/mod.jar".to_string(),
                filename: "mod.jar".to_string(),
                size: 2048,
                sha1: Some("deadbeef".to_string()),
                sha512: Some("cafebabe".to_string()),
            })
        );
        assert_eq!(
            av.dependencies,
            vec![AssetDependency {
                host: ProjectHost::Modrinth,
                project_id: "P7dR8mSH".to_string(),
                version_id: Some("depVer".to_string()),
                dependency_type: DependencyType::Required,
            }]
        );
    }
    #[tokio::test]
    async fn test_project_detail_batch_url_from_and_fetch_batch() {
        use tokio::io::AsyncWriteExt;
        use tokio::net::TcpListener;

        let ids = vec!["AANobbMI".to_string(), "P7dR8mSH".to_string()];
        let batch_url = ProjectDetail::batch_url("https://api.modrinth.com/v2/", &ids);
        assert!(batch_url.starts_with("https://api.modrinth.com/v2/projects?"));
        let parsed = url::Url::parse(&batch_url).expect("parse batch url");
        let pairs: std::collections::HashMap<String, String> =
            parsed.query_pairs().into_owned().collect();
        assert_eq!(
            pairs.get("ids").map(String::as_str),
            Some(r#"["AANobbMI","P7dR8mSH"]"#)
        );

        let details = vec![ProjectDetail {
            id: "P7dR8mSH".to_string(),
            project_type: ProjectType::Mod,
            slug: "fabric-api".to_string(),
            title: "Fabric API".to_string(),
            description: "Core hooks".to_string(),
            categories: vec!["library".to_string()],
            icon_url: Some("https://cdn.modrinth.com/data/P7dR8mSH/icon.png".to_string()),
            downloads: 80_000_000,
        }];

        let item = AssetItemData::from(details[0].clone());
        assert_eq!(item.host, ProjectHost::Modrinth);
        assert_eq!(item.project_type, ProjectType::Mod);
        assert_eq!(item.project_id, "P7dR8mSH");
        assert_eq!(item.title, "Fabric API");
        assert_eq!(item.author, "");
        assert_eq!(item.description, "Core hooks");
        assert_eq!(
            item.icon_url.as_deref(),
            Some("https://cdn.modrinth.com/data/P7dR8mSH/icon.png")
        );
        assert_eq!(item.downloads, 80_000_000);
        assert_eq!(item.display_categories, vec!["library"]);
        assert_eq!(item.latest_version, None);
        assert_eq!(
            item.website_url.as_deref(),
            Some("https://modrinth.com/mod/fabric-api")
        );

        let client = no_proxy_client();

        // Empty slice returns Ok(vec![]) immediately without hitting network.
        let empty = ProjectDetail::fetch_batch(&client, &[], DownloadSource::Official)
            .await
            .expect("empty ids should succeed");
        assert!(empty.is_empty());

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock modrinth server");
        let addr = listener.local_addr().expect("get local addr");
        let resp_body = serde_json::to_string(&details).expect("serialize details");

        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept conn");
            let (req_line, _) = read_http_request(&mut stream).await;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                resp_body.len(),
                resp_body
            );
            stream
                .write_all(resp.as_bytes())
                .await
                .expect("write mock response");
            req_line
        });

        let base_url = format!("http://{addr}/v2/");
        let loaded = ProjectDetail::fetch_batch_with_base_url(&client, &ids, &base_url)
            .await
            .expect("should fetch ProjectDetail list from mock server");

        let req_line = server.await.expect("join mock server");
        assert!(
            req_line.starts_with("GET "),
            "expected GET request, got: {req_line}"
        );
        let target = req_line
            .split_whitespace()
            .nth(1)
            .expect("request target in request line");
        let parsed = url::Url::parse(&format!("http://localhost{target}")).expect("parse url");
        assert_eq!(parsed.path(), "/v2/projects");
        let pairs: HashMap<String, String> = parsed.query_pairs().into_owned().collect();
        assert_eq!(
            pairs.get("ids").map(String::as_str),
            Some(r#"["AANobbMI","P7dR8mSH"]"#)
        );
        assert_eq!(loaded, details);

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

        let err = ProjectDetail::fetch_batch_with_base_url(
            &client,
            &ids,
            &format!("http://{err_addr}/v2"),
        )
        .await
        .expect_err("502 response should fail");
        assert!(matches!(err, crate::MinecraftError::Http(_)));
        err_server.await.expect("join error server");
    }
    #[test]
    fn test_modrinth_website_url() {
        assert_eq!(
            modrinth_website_url(ProjectType::Mod, "sodium", "AANobbMI").as_deref(),
            Some("https://modrinth.com/mod/sodium")
        );
        assert_eq!(
            modrinth_website_url(ProjectType::Modpack, "fabulously-optimized", "1KVo5zza")
                .as_deref(),
            Some("https://modrinth.com/modpack/fabulously-optimized")
        );
        assert_eq!(
            modrinth_website_url(ProjectType::ResourcePack, "  ", "pack123").as_deref(),
            Some("https://modrinth.com/resourcepack/pack123")
        );
        assert_eq!(
            modrinth_website_url(ProjectType::Shader, "bsl-shaders", "shader1").as_deref(),
            Some("https://modrinth.com/shader/bsl-shaders")
        );
        assert_eq!(modrinth_website_url(ProjectType::Mod, "  ", ""), None);
    }

    #[test]
    fn test_project_detail_website_url() {
        let mut detail = ProjectDetail {
            id: "AANobbMI".to_string(),
            project_type: ProjectType::Mod,
            slug: "sodium".to_string(),
            title: "Sodium".to_string(),
            description: "Renderer".to_string(),
            categories: Vec::new(),
            icon_url: None,
            downloads: 100,
        };
        assert_eq!(
            detail.website_url().as_deref(),
            Some("https://modrinth.com/mod/sodium")
        );

        detail.slug = "   ".to_string();
        assert_eq!(
            detail.website_url().as_deref(),
            Some("https://modrinth.com/mod/AANobbMI")
        );

        detail.id = "".to_string();
        assert_eq!(detail.website_url(), None);
    }
    #[tokio::test]
    async fn test_project_detail_fetch_batch_dedup_filter_and_chunking() {
        use tokio::io::AsyncWriteExt;
        use tokio::net::TcpListener;

        let client = no_proxy_client();

        // Whitespace-only IDs return empty immediately without hitting network.
        let blank = ProjectDetail::fetch_batch(
            &client,
            &["  ".to_string(), "\t".to_string()],
            DownloadSource::Official,
        )
        .await
        .expect("blank ids should succeed");
        assert!(blank.is_empty());

        // 103 unique IDs with duplicates, leading/trailing spaces, and reverse order
        // should normalize, sort, dedup, and split into chunks of 100 + 3.
        let sorted_ids: Vec<String> = (1..=103).map(|i| format!("id{i:03}")).collect();
        let mut input_ids: Vec<String> = sorted_ids.iter().rev().cloned().collect();
        input_ids.push("  id001  ".to_string());
        input_ids.push("   ".to_string());
        input_ids.push("id103".to_string());

        let chunk1: Vec<String> = sorted_ids[..100].to_vec();
        let chunk2: Vec<String> = sorted_ids[100..].to_vec();

        let make_detail = |id: &str| ProjectDetail {
            id: id.to_string(),
            project_type: ProjectType::Mod,
            slug: format!("slug-{id}"),
            title: format!("Mod {id}"),
            description: "Desc".to_string(),
            categories: Vec::new(),
            icon_url: None,
            downloads: 10,
        };

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock modrinth server");
        let addr = listener.local_addr().expect("get local addr");

        let resp_bodies = [
            serde_json::to_string(&vec![make_detail("id001")]).expect("serialize chunk1"),
            serde_json::to_string(&vec![make_detail("id103")]).expect("serialize chunk2"),
        ];

        let server = tokio::spawn(async move {
            let mut captured_ids = Vec::new();
            for body in resp_bodies {
                let (mut stream, _) = listener.accept().await.expect("accept conn");
                let (req_line, _) = read_http_request(&mut stream).await;
                assert!(
                    req_line.starts_with("GET "),
                    "expected GET request, got: {req_line}"
                );
                let target = req_line
                    .split_whitespace()
                    .nth(1)
                    .expect("request target in request line");
                let parsed =
                    url::Url::parse(&format!("http://localhost{target}")).expect("parse url");
                assert_eq!(parsed.path(), "/v2/projects");
                let pairs: HashMap<String, String> = parsed.query_pairs().into_owned().collect();
                let ids_json = pairs.get("ids").expect("ids query param");
                let req_ids: Vec<String> =
                    serde_json::from_str(ids_json).expect("parse ids query json");
                captured_ids.push(req_ids);

                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                stream
                    .write_all(resp.as_bytes())
                    .await
                    .expect("write mock chunk response");
            }
            captured_ids
        });

        let base_url = format!("http://{addr}/v2");
        let loaded = ProjectDetail::fetch_batch_with_base_url(&client, &input_ids, &base_url)
            .await
            .expect("should fetch chunked project details from mock server");

        let captured_ids = server.await.expect("join mock server");
        assert_eq!(captured_ids, vec![chunk1, chunk2]);

        let loaded_ids: Vec<&str> = loaded.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(loaded_ids, vec!["id001", "id103"]);

        // Non-2xx HTTP status on a subsequent chunk propagates Http error.
        let err_listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mid-chunk error server");
        let err_addr = err_listener.local_addr().expect("get error addr");
        let chunk1_body =
            serde_json::to_string(&vec![make_detail("id001")]).expect("serialize chunk1");
        let err_server = tokio::spawn(async move {
            let (mut stream, _) = err_listener.accept().await.expect("accept chunk1 conn");
            let _ = read_http_request(&mut stream).await;
            let ok_resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                chunk1_body.len(),
                chunk1_body
            );
            stream
                .write_all(ok_resp.as_bytes())
                .await
                .expect("write chunk1 response");

            let (mut stream, _) = err_listener.accept().await.expect("accept chunk2 conn");
            let _ = read_http_request(&mut stream).await;
            let err_resp =
                "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            stream
                .write_all(err_resp.as_bytes())
                .await
                .expect("write chunk2 502 response");
        });

        let err = ProjectDetail::fetch_batch_with_base_url(
            &client,
            &input_ids,
            &format!("http://{err_addr}/v2"),
        )
        .await
        .expect_err("502 response on second chunk should fail");
        assert!(matches!(err, crate::MinecraftError::Http(_)));
        err_server.await.expect("join mid-chunk error server");
    }

    async fn read_http_request(stream: &mut tokio::net::TcpStream) -> (String, Vec<u8>) {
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

        let mut content_length = 0usize;
        for line in lines {
            if let Some((name, value)) = line.split_once(':')
                && name.trim().eq_ignore_ascii_case("content-length")
            {
                content_length = value.trim().parse().expect("valid content-length");
            }
        }

        let mut body = buf[header_end..].to_vec();
        while body.len() < content_length {
            let n = stream.read(&mut tmp).await.expect("read http body");
            assert!(n > 0, "unexpected EOF before body end");
            body.extend_from_slice(&tmp[..n]);
        }
        body.truncate(content_length);

        (request_line, body)
    }

    fn no_proxy_client() -> reqwest::Client {
        reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("create test client")
    }

    #[tokio::test]
    async fn test_fetch_versions_by_sha1_empty_chunking_normalization_and_errors() {
        use tokio::io::AsyncWriteExt;
        use tokio::net::TcpListener;

        let client = no_proxy_client();

        // Empty and whitespace-only inputs return empty without making HTTP requests.
        let empty = fetch_versions_by_sha1_with_base_url(&client, &[], "http://127.0.0.1:1")
            .await
            .expect("empty hashes should succeed");
        assert!(empty.is_empty());

        let blank = fetch_versions_by_sha1_with_base_url(
            &client,
            &["   ".to_string(), "\n\t".to_string()],
            "http://127.0.0.1:1",
        )
        .await
        .expect("blank hashes should succeed");
        assert!(blank.is_empty());

        // 203 unique hashes with uppercase, whitespace, duplicates, and reverse order
        // should normalize to lowercase, sort, dedup, and chunk into 200 + 3.
        let sorted_hashes: Vec<String> = (1..=203).map(|i| format!("{i:040x}")).collect();
        let mut input_hashes: Vec<String> = sorted_hashes.iter().rev().cloned().collect();
        input_hashes.push(format!("  {}  ", sorted_hashes[0].to_ascii_uppercase()));
        input_hashes.push("   ".to_string());
        input_hashes.push(sorted_hashes[202].to_ascii_uppercase());

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock modrinth server");
        let addr = listener.local_addr().expect("get local addr");

        let hash_first = sorted_hashes[0].clone();
        let hash_last = sorted_hashes[202].clone();

        let server = tokio::spawn(async move {
            let mut captured = Vec::new();
            for chunk_idx in 0..2 {
                let (mut stream, _) = listener.accept().await.expect("accept conn");
                let (req_line, body) = read_http_request(&mut stream).await;
                let parsed: serde_json::Value =
                    serde_json::from_slice(&body).expect("parse request json");
                captured.push((req_line, parsed));

                let (key, ver_id, proj_id) = if chunk_idx == 0 {
                    (&hash_first, "ver-1", "proj-1")
                } else {
                    (&hash_last, "ver-2", "proj-2")
                };

                let resp_json = serde_json::json!({
                    key: {
                        "id": ver_id,
                        "project_id": proj_id,
                        "name": format!("Version {ver_id}"),
                        "version_number": "1.0.0",
                        "game_versions": ["1.21.1"],
                        "version_type": "release",
                        "loaders": ["fabric"],
                        "featured": true,
                        "date_published": "2026-01-01T00:00:00Z",
                        "downloads": 123,
                        "files": []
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
                    .expect("write mock modrinth response");
            }
            captured
        });

        let base_url = format!("http://{addr}/v2/");
        let versions = fetch_versions_by_sha1_with_base_url(&client, &input_hashes, &base_url)
            .await
            .expect("fetch_versions_by_sha1_with_base_url should succeed");

        let captured = server.await.expect("join mock modrinth server");
        assert_eq!(captured.len(), 2);
        assert_eq!(captured[0].0, "POST /v2/version_files HTTP/1.1");
        assert_eq!(
            captured[0].1,
            serde_json::json!({
                "hashes": &sorted_hashes[..200],
                "algorithm": "sha1",
            })
        );
        assert_eq!(
            captured[1].1,
            serde_json::json!({
                "hashes": &sorted_hashes[200..],
                "algorithm": "sha1",
            })
        );

        assert_eq!(versions.len(), 2);
        assert_eq!(
            versions
                .get(&sorted_hashes[0])
                .map(|v| (v.id.as_str(), v.project_id.as_str())),
            Some(("ver-1", "proj-1"))
        );
        assert_eq!(
            versions
                .get(&sorted_hashes[202])
                .map(|v| (v.id.as_str(), v.project_id.as_str())),
            Some(("ver-2", "proj-2"))
        );

        // Non-2xx HTTP status returns an error.
        let err_listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind error server");
        let err_addr = err_listener.local_addr().expect("get error addr");
        let err_server = tokio::spawn(async move {
            let (mut stream, _) = err_listener.accept().await.expect("accept error conn");
            let _ = read_http_request(&mut stream).await;
            let resp = "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            stream
                .write_all(resp.as_bytes())
                .await
                .expect("write 503 response");
        });

        let err = fetch_versions_by_sha1_with_base_url(
            &client,
            &[sorted_hashes[0].clone()],
            &format!("http://{err_addr}"),
        )
        .await
        .expect_err("503 response should fail");
        assert!(matches!(err, crate::MinecraftError::Http(_)));
        err_server.await.expect("join error server");
    }

    #[tokio::test]
    async fn test_fetch_latest_versions_empty_chunking_and_errors() {
        use tokio::io::AsyncWriteExt;
        use tokio::net::TcpListener;

        let client = no_proxy_client();

        // Empty and whitespace-only hashes return empty without HTTP requests.
        let empty = fetch_latest_versions_with_base_url(
            &client,
            &[],
            &["fabric"],
            &["1.21.1"],
            "http://127.0.0.1:1",
        )
        .await
        .expect("empty hashes should succeed");
        assert!(empty.is_empty());

        let blank = fetch_latest_versions_with_base_url(
            &client,
            &["  ".to_string(), "\t".to_string()],
            &["fabric"],
            &["1.21.1"],
            "http://127.0.0.1:1",
        )
        .await
        .expect("blank hashes should succeed");
        assert!(blank.is_empty());

        // 202 unique hashes should normalize, sort, dedup, and chunk into 200 + 2.
        let sorted_hashes: Vec<String> = (1..=202).map(|i| format!("{i:040x}")).collect();
        let mut input_hashes: Vec<String> = sorted_hashes.iter().rev().cloned().collect();
        input_hashes.push(format!("  {}  ", sorted_hashes[0].to_ascii_uppercase()));
        input_hashes.push(" ".to_string());

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock modrinth server");
        let addr = listener.local_addr().expect("get local addr");

        let hash_first = sorted_hashes[0].clone();
        let hash_last = sorted_hashes[201].clone();

        let server = tokio::spawn(async move {
            let mut captured = Vec::new();
            for chunk_idx in 0..2 {
                let (mut stream, _) = listener.accept().await.expect("accept conn");
                let (req_line, body) = read_http_request(&mut stream).await;
                let parsed: serde_json::Value =
                    serde_json::from_slice(&body).expect("parse request json");
                captured.push((req_line, parsed));

                let (key, ver_id, proj_id) = if chunk_idx == 0 {
                    (&hash_first, "latest-1", "proj-1")
                } else {
                    (&hash_last, "latest-2", "proj-2")
                };

                let resp_json = serde_json::json!({
                    key: {
                        "id": ver_id,
                        "project_id": proj_id,
                        "name": format!("Latest {ver_id}"),
                        "version_number": "2.0.0",
                        "game_versions": ["1.21.1"],
                        "version_type": "release",
                        "loaders": ["quilt", "fabric"],
                        "featured": false,
                        "date_published": "2026-02-01T00:00:00Z",
                        "downloads": 456,
                        "files": []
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
                    .expect("write mock modrinth response");
            }
            captured
        });

        let base_url = format!("http://{addr}/v2/");
        let latest = fetch_latest_versions_with_base_url(
            &client,
            &input_hashes,
            &["quilt", "fabric"],
            &["1.21.1"],
            &base_url,
        )
        .await
        .expect("fetch_latest_versions_with_base_url should succeed");

        let captured = server.await.expect("join mock modrinth server");
        assert_eq!(captured.len(), 2);
        assert_eq!(captured[0].0, "POST /v2/version_files/update HTTP/1.1");
        assert_eq!(
            captured[0].1,
            serde_json::json!({
                "hashes": &sorted_hashes[..200],
                "algorithm": "sha1",
                "loaders": ["quilt", "fabric"],
                "game_versions": ["1.21.1"],
            })
        );
        assert_eq!(
            captured[1].1,
            serde_json::json!({
                "hashes": &sorted_hashes[200..],
                "algorithm": "sha1",
                "loaders": ["quilt", "fabric"],
                "game_versions": ["1.21.1"],
            })
        );

        assert_eq!(latest.len(), 2);
        assert_eq!(
            latest.get(&sorted_hashes[0]).map(|v| v.id.as_str()),
            Some("latest-1")
        );
        assert_eq!(
            latest.get(&sorted_hashes[201]).map(|v| v.id.as_str()),
            Some("latest-2")
        );

        // Non-2xx status propagates Http error.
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

        let err = fetch_latest_versions_with_base_url(
            &client,
            &[sorted_hashes[0].clone()],
            &["fabric"],
            &["1.21.1"],
            &format!("http://{err_addr}"),
        )
        .await
        .expect_err("500 response should fail");
        assert!(matches!(err, crate::MinecraftError::Http(_)));
        err_server.await.expect("join error server");
    }
}
