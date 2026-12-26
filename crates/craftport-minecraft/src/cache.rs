// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::error::Result;
use craftport_common::cache::disk::fetch_request;
use serde::{Serialize, de::DeserializeOwned};
use std::{path::Path, time::Duration};

pub const DEFAULT_MANIFEST_TTL: Duration = Duration::from_secs(3600);

/// Fetch JSON data with TTL caching per download source and offline fallback to expired cache.
pub async fn fetch_cached_json<T>(
    client: &reqwest::Client,
    url: &str,
    cache_dir: &Path,
    ttl: Duration,
    download_source: crate::mirror::DownloadSource,
    force_refresh: bool,
) -> Result<T>
where
    T: Serialize + DeserializeOwned + Clone,
{
    // Store the cache separately for each download source.
    // This ensures that when a download source has not synchronized the latest version, the version list will not show unsupported versions.
    let url = download_source.rewrite_url(url);

    Ok(fetch_request(client.get(&url), &url, cache_dir, ttl, force_refresh).await?)
}

#[cfg(test)]
mod tests {
    use craftport_common::{
        cache::disk::{DiskCached, key_for_url},
        fs::TempDirGuard,
    };

    use super::*;

    #[tokio::test]
    async fn test_fetch_cached_json_from_fresh_local_cache() {
        let temp = TempDirGuard::create_in_temp("fetch_cached_valid")
            .expect("failed to create temp test dir");
        let dummy_url = "https://example.com/test_data.json";
        let cache_key = key_for_url(dummy_url);
        let cache_path = temp.path().join(cache_key);

        let data = vec!["entry1".to_string(), "entry2".to_string()];
        let cached = DiskCached::new(data.clone(), Duration::from_secs(3600))
            .expect("failed to create cached");
        cached
            .save_to_file(&cache_path)
            .expect("failed to save cache");

        let client = craftport_common::test_util::test_http_client();
        let loaded: Vec<String> = fetch_cached_json(
            &client,
            dummy_url,
            temp.path(),
            Duration::from_secs(3600),
            crate::mirror::DownloadSource::Official,
            false,
        )
        .await
        .expect("should load from fresh cache without network");

        assert_eq!(loaded, data);
    }

    #[tokio::test]
    async fn test_fetch_cached_json_force_refresh_bypasses_cache() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let temp = TempDirGuard::create_in_temp("fetch_cached_force_refresh")
            .expect("failed to create temp test dir");

        // 1. Start a local mock server returning new data
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/new_data.json"))
            .respond_with(ResponseTemplate::new(200).set_body_json(vec!["fresh_network_entry"]))
            .expect(1)
            .mount(&server)
            .await;
        let url = format!("{}/new_data.json", server.uri());
        let cache_key = key_for_url(&url);
        let cache_path = temp.path().join(cache_key);

        // 2. Pre-seed local cache with old data (still fresh!)
        let old_data = vec!["cached_old_entry".to_string()];
        let cached =
            DiskCached::new(old_data.clone(), Duration::from_secs(3600)).expect("create cached");
        cached.save_to_file(&cache_path).expect("save cache");

        let client = craftport_common::test_util::test_http_client();
        // 3. fetch with force_refresh = true: should bypass fresh cache and fetch from server
        let loaded: Vec<String> = fetch_cached_json(
            &client,
            &url,
            temp.path(),
            Duration::from_secs(3600),
            crate::mirror::DownloadSource::Official,
            true,
        )
        .await
        .expect("should fetch from mock server when force_refresh is true");

        assert_eq!(loaded, vec!["fresh_network_entry".to_string()]);

        // 4. Verify that the cache file on disk was updated with the fresh data
        let reloaded: DiskCached<Vec<String>> =
            DiskCached::load_from_file(&cache_path).expect("load updated cache");
        assert_eq!(reloaded.data, vec!["fresh_network_entry".to_string()]);
    }
}
