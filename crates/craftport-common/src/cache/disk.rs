// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::{CacheError, cache::Result, hash::sha1_hex};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tracing::{debug, warn};

pub fn key_for_url(url: &str) -> String {
    format!("{}.json", sha1_hex(url))
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DiskCached<T> {
    /// The date the cache was created.
    pub cached_at: u64,
    pub ttl_secs: u64,
    pub data: T,
}

impl<T> DiskCached<T> {
    pub fn new(data: T, ttl: Duration) -> Result<Self> {
        let cached_at = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();

        Ok(Self {
            cached_at,
            ttl_secs: ttl.as_secs(),
            data,
        })
    }

    pub fn is_fresh(&self) -> Result<bool> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();

        Ok(now.saturating_sub(self.cached_at) < self.ttl_secs)
    }
}

impl<T: Serialize + DeserializeOwned> DiskCached<T> {
    pub fn load_from_file(path: &Path) -> Result<Self> {
        let content = fs::read_to_string(path).map_err(|source| CacheError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let cached = serde_json::from_str(&content)?;
        Ok(cached)
    }

    pub fn save_to_file(&self, path: &Path) -> Result<()> {
        let content = serde_json::to_string_pretty(self)?;

        crate::fs::write_atomic(path, content.as_bytes()).map_err(|source| CacheError::Io {
            path: path.to_path_buf(),
            source,
        })?;

        Ok(())
    }
}

pub fn verify_sha1(bytes: &[u8], expected_sha1: &str, target: &str) -> Result<()> {
    // Mod loaders such as Fabric do not provide a SHA-1 for profile JSON
    if expected_sha1.is_empty() {
        return Ok(());
    }

    let actual = sha1_hex(bytes);

    if !actual.eq_ignore_ascii_case(expected_sha1) {
        return Err(CacheError::HashMismatch {
            target: target.to_string(),
            expected: expected_sha1.to_string(),
            actual,
        });
    }

    Ok(())
}
/// First load from the local cache; if the hash does not match, fetch from the URL and save it locally.
pub async fn fetch_verified_json<T: DeserializeOwned>(
    client: &reqwest::Client,
    url: &str,
    expected_sha1: &str,
    target_id: &str,
    cache_path: &Path,
) -> Result<T> {
    if cache_path.exists() {
        match fs::read(cache_path) {
            Ok(bytes) => {
                if verify_sha1(&bytes, expected_sha1, target_id).is_ok()
                    && let Ok(parsed) = serde_json::from_slice::<T>(&bytes)
                {
                    debug!(
                        "Loaded verified metadata for '{}' from {}",
                        target_id,
                        cache_path.display()
                    );
                    return Ok(parsed);
                }

                warn!(
                    "Local cached file at {} failed verification or parsing, re-fetching",
                    cache_path.display()
                );
            }
            Err(err) => {
                warn!(
                    "Failed to read cached file at {}: {err}",
                    cache_path.display()
                );
            }
        }
    }

    let response = client.get(url).send().await?.error_for_status()?;
    let bytes = response.bytes().await?;

    verify_sha1(&bytes, expected_sha1, target_id)?;
    let parsed: T = serde_json::from_slice(&bytes)?;

    if let Err(err) = crate::fs::write_atomic(cache_path, &bytes) {
        warn!("Failed to save file to {}: {err}", cache_path.display());
    }

    Ok(parsed)
}

/// Fetches TTL-cached JSON from a pre-built request, with offline fallback to expired cache.
pub async fn fetch_request<T>(
    request: reqwest::RequestBuilder,
    cache_key_seed: &str,
    cache_dir: &Path,
    ttl: Duration,
    force_refresh: bool,
) -> Result<T>
where
    T: Serialize + DeserializeOwned + Clone,
{
    let cache_path = cache_dir.join(key_for_url(cache_key_seed));
    let cached = DiskCached::<T>::load_from_file(&cache_path).ok();

    // Only when it is not a forced refresh should a valid fresh cache be returned directly
    if !force_refresh {
        // If a clock anomaly occurs, unwrap_or(false) ensures that it does not abort early and instead continues to issue the network request below.
        if let Some(ref entry) = cached
            && entry.is_fresh().unwrap_or(false)
        {
            debug!("Using fresh cache from {}", cache_path.display());
            return Ok(entry.data.clone());
        }
    }

    let fetch_result: Result<T> = async {
        let response = request.send().await?.error_for_status()?;
        Ok(response.json().await?)
    }
    .await;

    match fetch_result {
        Ok(data) => {
            if let Err(err) =
                DiskCached::new(data.clone(), ttl).and_then(|entry| entry.save_to_file(&cache_path))
            {
                warn!("Failed to save cache to {}: {err}", cache_path.display());
            }
            Ok(data)
        }
        Err(err) => {
            // Fallback to expired cache when offline or network fails
            if let Some(entry) = cached {
                warn!(
                    "Network fetch failed ({err}), falling back to expired cache from {}",
                    cache_path.display()
                );
                Ok(entry.data)
            } else {
                Err(err)
            }
        }
    }
}
