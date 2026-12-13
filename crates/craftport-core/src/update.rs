// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::Path;
use std::time::Duration;

use craftport_minecraft::Cached;
use reqwest::StatusCode;
use reqwest::header;
use serde::Deserialize;
use serde::Serialize;

use crate::CoreError;
use crate::Result;

const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/craftportapp/craft-port/releases/latest";

const RELEASE_URL_PREFIX: &str = "https://github.com/craftportapp/craft-port/releases/";

pub const CHECK_TTL: Duration = Duration::from_secs(24 * 3600);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RESPONSE_BYTES: usize = 1024 * 1024; // 1MB

fn parse_version(raw: &str) -> Result<semver::Version> {
    let trimmed = raw.trim();
    let normalized = trimmed.strip_prefix(['v', 'V']).unwrap_or(trimmed);

    semver::Version::parse(normalized).map_err(|err| CoreError::UpdateCheckFailed {
        reason: format!("Invalid version '{raw}': {err}"),
    })
}

fn validate_release_url(url: &str) -> Result<()> {
    let invalid = || CoreError::InvalidUpdateUrl {
        url: url.to_string(),
    };

    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(invalid());
    }

    let parsed = reqwest::Url::parse(url).map_err(|_| invalid())?;
    if parsed.scheme() != "https"
        || parsed.host_str() != Some("github.com")
        || parsed.port().is_some()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err(invalid());
    }

    let Some(rest) = parsed
        .path()
        .strip_prefix("/craftportapp/craft-port/releases/")
    else {
        return Err(invalid());
    };
    if rest.is_empty() || !parsed.as_str().starts_with(RELEASE_URL_PREFIX) {
        return Err(invalid());
    }

    // Reject percent-encoded traversal or separator bytes in path segments.

    let lower_rest = rest.to_ascii_lowercase();
    if lower_rest.contains("%2e") || lower_rest.contains("%2f") || lower_rest.contains("%5c") {
        return Err(invalid());
    }

    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: String,
    pub url: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct UpdateCacheState {
    // ETag to prevent exceeding rate limits
    etag: Option<String>,
    latest_version: Option<String>,
    release_url: Option<String>,
}

impl UpdateCacheState {
    fn newer_release(&self, current: &semver::Version) -> Option<ReleaseInfo> {
        let version_str = self.latest_version.as_deref()?;
        let url = self.release_url.as_deref()?;
        let latest = parse_version(version_str).ok()?;
        validate_release_url(url).ok()?;

        (latest.pre.is_empty() && latest > *current).then(|| ReleaseInfo {
            version: latest.to_string(),
            url: url.to_string(),
        })
    }
}

#[derive(Debug, Deserialize)]
struct GitHubReleaseResponse {
    tag_name: String,
    html_url: String,
    draft: bool,
    prerelease: bool,
}

async fn read_bounded_body(mut response: reqwest::Response) -> Result<Vec<u8>> {
    if let Some(len) = response.content_length()
        && len > MAX_RESPONSE_BYTES as u64
    {
        return Err(CoreError::UpdateCheckFailed {
            reason: format!(
                "Response size {len} bytes exceeds limit of {MAX_RESPONSE_BYTES} bytes"
            ),
        });
    }

    let mut bytes_read: usize = 0;
    let mut buf = Vec::new();

    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|err| CoreError::UpdateCheckFailed {
            reason: err.to_string(),
        })?
    {
        bytes_read = bytes_read.saturating_add(chunk.len());
        if bytes_read > MAX_RESPONSE_BYTES {
            return Err(CoreError::UpdateCheckFailed {
                reason: format!("Response exceeded limit of {MAX_RESPONSE_BYTES} bytes"),
            });
        }
        buf.extend_from_slice(&chunk);
    }

    Ok(buf)
}

pub async fn check_for_updates_with(
    client: &reqwest::Client,
    cache_path: &Path,
    current_version: &str,
    api_url: &str,
) -> Result<Option<ReleaseInfo>> {
    let current = parse_version(current_version)?;

    let cached = Cached::<UpdateCacheState>::load_from_file(cache_path).ok();
    if let Some(ref entry) = cached
        && entry.is_fresh().unwrap_or(false)
    {
        return Ok(entry.data.newer_release(&current));
    }

    let mut state = cached.map(|c| c.data).unwrap_or_default();

    let mut request = client
        .get(api_url)
        .header(header::ACCEPT, "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .timeout(REQUEST_TIMEOUT);

    if let Some(etag) = state.etag.as_deref() {
        request = request.header(header::IF_NONE_MATCH, etag);
    }

    let response = request
        .send()
        .await
        .map_err(|err| CoreError::UpdateCheckFailed {
            reason: err.to_string(),
        })?;

    let status = response.status();
    let response_etag = response
        .headers()
        .get(header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    // A NOT_MODIFIED (304) response does not count toward the API rate limit
    if status == StatusCode::NOT_MODIFIED {
        if let Some(etag) = response_etag {
            state.etag = Some(etag);
        }
        let info = state.newer_release(&current);
        Cached::new(state, CHECK_TTL)?.save_to_file(cache_path)?;
        return Ok(info);
    }

    if !status.is_success() {
        return Err(CoreError::UpdateCheckFailed {
            reason: format!("GitHub API returned HTTP {status}"),
        });
    }

    let body = read_bounded_body(response).await?;
    let release: GitHubReleaseResponse = serde_json::from_slice(&body)?;

    let stable_release = if !release.draft && !release.prerelease {
        let latest = parse_version(&release.tag_name)?;
        if latest.pre.is_empty() {
            validate_release_url(&release.html_url)?;
            Some((latest.to_string(), release.html_url))
        } else {
            None
        }
    } else {
        None
    };

    state.etag = response_etag;
    match stable_release {
        Some((version, url)) => {
            state.latest_version = Some(version);
            state.release_url = Some(url);
        }
        None => {
            state.latest_version = None;
            state.release_url = None;
        }
    }

    let info = state.newer_release(&current);
    Cached::new(state, CHECK_TTL)?.save_to_file(cache_path)?;

    Ok(info)
}

pub async fn check_for_updates(
    client: &reqwest::Client,
    cache_path: &Path,
) -> Result<Option<ReleaseInfo>> {
    check_for_updates_with(
        client,
        cache_path,
        env!("CARGO_PKG_VERSION"),
        GITHUB_LATEST_RELEASE_URL,
    )
    .await
}
