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

/*
#[cfg(test)]
mod tests {
    use craftport_common::fs::TempDirGuard;
    use sha1::{Digest, Sha1};

    use super::*;

    #[test]
    fn test_cache_key_for_url() {
        let key1 =
            cache_key_for_url("https://piston-meta.mojang.com/mc/game/version_manifest_v2.json");
        let key2 =
            cache_key_for_url("https://piston-meta.mojang.com/mc/game/version_manifest_v2.json");
        let key3 = cache_key_for_url("https://example.com/other.json");

        assert_eq!(key1, key2);
        assert_ne!(key1, key3);
        assert!(key1.ends_with(".json"));
        // SHA1 is 40 hex chars + 5 for ".json"
        assert_eq!(key1.len(), 45);
    }

    #[test]
    fn test_cached_freshness() {
        let cached = Cached::new("manifest_data".to_string(), Duration::from_secs(3600))
            .expect("failed to create cached");
        assert!(cached.is_fresh().expect("failed to check freshness"));

        let expired = Cached {
            cached_at: cached.cached_at.saturating_sub(100),
            ttl_secs: 10,
            data: "manifest_data".to_string(),
        };
        assert!(!expired.is_fresh().expect("failed to check freshness"));
    }

    #[test]
    fn test_cached_save_and_load_roundtrip() {
        let temp =
            TempDirGuard::create_in_temp("roundtrip").expect("failed to create temp test dir");
        let cache_file = temp.path().join("cache.json");

        let cached = Cached::new("test_payload".to_string(), Duration::from_secs(120))
            .expect("failed to create cached");
        cached
            .save_to_file(&cache_file)
            .expect("failed to save cached to file");

        let loaded: Cached<String> =
            Cached::load_from_file(&cache_file).expect("failed to load cached from file");
        assert_eq!(loaded.data, "test_payload");
        assert_eq!(loaded.cached_at, cached.cached_at);
        assert_eq!(loaded.ttl_secs, cached.ttl_secs);
    }

    #[test]
    fn test_cached_load_from_nonexistent_file() {
        let temp = TempDirGuard::create_in_temp("missing").expect("failed to create temp test dir");
        let cache_file = temp.path().join("nonexistent.json");

        let result = Cached::<String>::load_from_file(&cache_file);
        assert!(matches!(result, Err(MinecraftError::Io { .. })));
    }

    #[test]
    fn test_cached_load_from_invalid_json() {
        let temp =
            TempDirGuard::create_in_temp("invalid_json").expect("failed to create temp test dir");
        let cache_file = temp.path().join("invalid.json");

        fs::write(&cache_file, "not valid json").expect("failed to write invalid json");
        let result = Cached::<String>::load_from_file(&cache_file);
        assert!(matches!(result, Err(MinecraftError::Json(_))));
    }

    #[test]
    fn test_verify_sha1() {
        let content = b"hello minecraft";
        let mut hasher = Sha1::new();
        hasher.update(content);
        let valid_sha1 = hex::encode(hasher.finalize());

        assert!(verify_sha1(content, &valid_sha1, "test-target").is_ok());
        // Verify case insensitivity
        assert!(verify_sha1(content, &valid_sha1.to_uppercase(), "test-target").is_ok());

        let result = verify_sha1(
            content,
            "0000000000000000000000000000000000000000",
            "test-target",
        );
        assert!(result.is_err());
        match result {
            Err(MinecraftError::HashMismatch {
                target,
                expected,
                actual,
            }) => {
                assert_eq!(target, "test-target");
                assert_eq!(expected, "0000000000000000000000000000000000000000");
                assert_eq!(actual, valid_sha1);
            }
            _ => panic!("Expected HashMismatch error"),
        }
    }

    #[tokio::test]
    async fn test_fetch_verified_json_from_valid_local_cache() {
        let temp = TempDirGuard::create_in_temp("fetch_verified_valid")
            .expect("failed to create temp test dir");
        let cache_file = temp.path().join("verified.json");

        let payload = r#"{"name":"test_entry","count":42}"#;
        fs::write(&cache_file, payload).expect("failed to write payload");

        let mut hasher = Sha1::new();
        hasher.update(payload.as_bytes());
        let expected_sha1 = hex::encode(hasher.finalize());

        let client = reqwest::Client::new();
        let parsed: serde_json::Value = fetch_verified_json(
            &client,
            "http://127.0.0.1:9/unused",
            &expected_sha1,
            "test_target",
            &cache_file,
        )
        .await
        .expect("should load from local cache without hitting network");

        assert_eq!(parsed["name"], "test_entry");
        assert_eq!(parsed["count"], 42);
    }

    #[test]
    fn test_verify_sha1_empty_expected_skips_check() {
        let content = b"arbitrary mod loader profile json bytes";
        assert!(verify_sha1(content, "", "test-target").is_ok());
    }

    #[tokio::test]
    async fn test_fetch_cached_json_from_fresh_local_cache() {
        let temp = TempDirGuard::create_in_temp("fetch_cached_valid")
            .expect("failed to create temp test dir");
        let dummy_url = "https://example.com/test_data.json";
        let cache_key = cache_key_for_url(dummy_url);
        let cache_path = temp.path().join(cache_key);

        let data = vec!["entry1".to_string(), "entry2".to_string()];
        let cached =
            Cached::new(data.clone(), Duration::from_secs(3600)).expect("failed to create cached");
        cached
            .save_to_file(&cache_path)
            .expect("failed to save cache");

        let client = reqwest::Client::new();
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
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let temp = TempDirGuard::create_in_temp("fetch_cached_force_refresh")
            .expect("failed to create temp test dir");

        // 1. Start a local mock server returning new data
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock server");
        let local_addr = listener.local_addr().expect("get local addr");
        let url = format!("http://{local_addr}/new_data.json");
        let cache_key = cache_key_for_url(&url);
        let cache_path = temp.path().join(cache_key);

        // 2. Pre-seed local cache with old data (still fresh!)
        let old_data = vec!["cached_old_entry".to_string()];
        let cached =
            Cached::new(old_data.clone(), Duration::from_secs(3600)).expect("create cached");
        cached.save_to_file(&cache_path).expect("save cache");

        let server_handle = tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf).await;
                let payload = br#"["fresh_network_entry"]"#;
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    payload.len()
                );
                let _ = stream.write_all(header.as_bytes()).await;
                let _ = stream.write_all(payload).await;
                let _ = stream.flush().await;
            }
        });

        let client = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("create test client");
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

        let _ = server_handle.await;

        assert_eq!(loaded, vec!["fresh_network_entry".to_string()]);

        // 4. Verify that the cache file on disk was updated with the fresh data
        let reloaded: Cached<Vec<String>> =
            Cached::load_from_file(&cache_path).expect("load updated cache");
        assert_eq!(reloaded.data, vec!["fresh_network_entry".to_string()]);
    }

    #[tokio::test]
    async fn test_fetch_cached_request_from_fresh_local_cache() {
        let temp = TempDirGuard::create_in_temp("fetch_cached_request_fresh")
            .expect("failed to create temp test dir");
        let cache_seed = r#"POST:https://api.example.com/v1/mods:{"modIds":[1,2]}"#;
        let cache_path = temp.path().join(cache_key_for_url(cache_seed));

        let data = vec!["cached_mod_1".to_string(), "cached_mod_2".to_string()];
        Cached::new(data.clone(), Duration::from_secs(3600))
            .expect("create cache")
            .save_to_file(&cache_path)
            .expect("save cache");

        let client = reqwest::Client::new();
        let req = client
            .post("http://127.0.0.1:9/unused")
            .header("x-api-key", "test-key");
        let loaded: Vec<String> = fetch_cached_request(
            req,
            cache_seed,
            temp.path(),
            Duration::from_secs(3600),
            false,
        )
        .await
        .expect("should load from fresh local cache without network");

        assert_eq!(loaded, data);
    }

    #[tokio::test]
    async fn test_fetch_cached_request_force_refresh_sends_custom_headers_and_body() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let temp = TempDirGuard::create_in_temp("fetch_cached_request_post")
            .expect("failed to create temp test dir");
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock server");
        let local_addr = listener.local_addr().expect("get local addr");
        let url = format!("http://{local_addr}/batch");
        let request_body = serde_json::json!({ "modIds": [1, 2] });
        let cache_seed = format!("POST:{url}:{request_body}");
        let cache_path = temp.path().join(cache_key_for_url(&cache_seed));

        // Pre-seed fresh old cache to verify force_refresh bypasses it
        Cached::new(vec!["stale_data".to_string()], Duration::from_secs(3600))
            .expect("create cache")
            .save_to_file(&cache_path)
            .expect("save cache");

        let server_handle = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept connection");
            let mut raw = Vec::new();
            let mut buf = [0u8; 1024];

            // Read until full HTTP headers and body (per Content-Length) arrive
            let header_end = loop {
                let n = stream.read(&mut buf).await.expect("read request");
                if n == 0 {
                    break None;
                }
                raw.extend_from_slice(&buf[..n]);
                if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    break Some(pos + 4);
                }
            };

            if let Some(body_start) = header_end {
                let headers_str = String::from_utf8_lossy(&raw[..body_start]);
                let content_len = headers_str
                    .lines()
                    .find_map(|line| {
                        let (k, v) = line.split_once(':')?;
                        k.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse::<usize>().ok())
                            .flatten()
                    })
                    .unwrap_or(0);
                while raw.len() < body_start + content_len {
                    let n = stream.read(&mut buf).await.expect("read body");
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buf[..n]);
                }
            }

            let payload = br#"["fresh_post_entry"]"#;
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload.len()
            );
            stream
                .write_all(header.as_bytes())
                .await
                .expect("write header");
            stream.write_all(payload).await.expect("write payload");
            stream.flush().await.expect("flush response");

            String::from_utf8_lossy(&raw).into_owned()
        });

        let client = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("create test client");
        let req = client
            .post(&url)
            .header("x-api-key", "secret-test-key")
            .header(reqwest::header::ACCEPT, "application/json")
            .json(&request_body);

        let loaded: Vec<String> = fetch_cached_request(
            req,
            &cache_seed,
            temp.path(),
            Duration::from_secs(3600),
            true,
        )
        .await
        .expect("should fetch fresh response from mock server");

        let received = server_handle.await.expect("join server task");
        let received_lower = received.to_ascii_lowercase();
        assert!(received.starts_with("POST /batch "));
        assert!(received_lower.contains("x-api-key: secret-test-key"));
        assert!(received_lower.contains("accept: application/json"));
        assert!(received.ends_with(r#"{"modIds":[1,2]}"#));

        assert_eq!(loaded, vec!["fresh_post_entry".to_string()]);
        let reloaded: Cached<Vec<String>> =
            Cached::load_from_file(&cache_path).expect("reload updated cache");
        assert_eq!(reloaded.data, vec!["fresh_post_entry".to_string()]);
    }

    #[tokio::test]
    async fn test_fetch_cached_request_error_fallback_and_uncached_error() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let temp = TempDirGuard::create_in_temp("fetch_cached_request_fallback")
            .expect("failed to create temp test dir");
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock server");
        let local_addr = listener.local_addr().expect("get local addr");
        let url = format!("http://{local_addr}/error");

        // Serve two HTTP 500 responses: one for expired-cache fallback, one for uncached error
        let server_handle = tokio::spawn(async move {
            for _ in 0..2 {
                if let Ok((mut stream, _)) = listener.accept().await {
                    let mut buf = [0u8; 512];
                    let _ = stream.read(&mut buf).await;
                    let response =
                        b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(response).await;
                    let _ = stream.flush().await;
                }
            }
        });

        let client = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("create test client");

        // 1. Expired cache exists -> fall back to expired cache on HTTP error
        let expired_seed = "fallback-seed";
        let expired_path = temp.path().join(cache_key_for_url(expired_seed));
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time")
            .as_secs();
        let expired = Cached {
            cached_at: now.saturating_sub(120),
            ttl_secs: 10,
            data: vec!["expired_fallback_value".to_string()],
        };
        expired
            .save_to_file(&expired_path)
            .expect("save expired cache");

        let fallback_loaded: Vec<String> = fetch_cached_request(
            client.get(&url),
            expired_seed,
            temp.path(),
            Duration::from_secs(60),
            false,
        )
        .await
        .expect("should fall back to expired cache on HTTP 500");
        assert_eq!(fallback_loaded, vec!["expired_fallback_value".to_string()]);

        // 2. No cache exists -> propagate HTTP error
        let err = fetch_cached_request::<Vec<String>>(
            client.get(&url),
            "uncached-seed",
            temp.path(),
            Duration::from_secs(60),
            false,
        )
        .await
        .expect_err("should return error when no cache exists");
        assert!(matches!(err, MinecraftError::Http(_)));

        let _ = server_handle.await;
    }
}

*/
