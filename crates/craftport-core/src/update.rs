// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::Path;
use std::time::Duration;

use craftport_common::cache::disk::DiskCached;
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

    let cached = DiskCached::<UpdateCacheState>::load_from_file(cache_path).ok();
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
        DiskCached::new(state, CHECK_TTL)?.save_to_file(cache_path)?;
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
    DiskCached::new(state, CHECK_TTL)?.save_to_file(cache_path)?;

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

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use craftport_common::fs::TempDirGuard;
    use craftport_common::test_util::test_http_client;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    /// Raw TCP helper strictly for malformed/chunked HTTP framing tests
    /// that cannot be represented with standard `wiremock` responses.
    async fn spawn_raw_framing_server(
        responses: Vec<Vec<u8>>,
    ) -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind raw framing server");
        let addr = listener.local_addr().expect("get raw server addr");
        let url = format!("http://{addr}/framed");

        let handle = tokio::spawn(async move {
            for response in responses {
                let (mut stream, _) = listener.accept().await.expect("accept connection");
                let mut raw = Vec::new();
                let mut buf = [0u8; 1024];
                loop {
                    let n = stream.read(&mut buf).await.expect("read request");
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buf[..n]);
                    if raw.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                let _ = stream.write_all(&response).await;
                let _ = stream.flush().await;
            }
        });

        (url, handle)
    }

    #[test]
    fn test_parse_version_valid_and_invalid() {
        assert_eq!(
            parse_version("0.3.0").expect("plain version"),
            semver::Version::new(0, 3, 0)
        );
        assert_eq!(
            parse_version("  v1.2.3  ").expect("lowercase v with whitespace"),
            semver::Version::new(1, 2, 3)
        );
        assert_eq!(
            parse_version("V2.0.0-rc.1").expect("uppercase V prerelease"),
            semver::Version::parse("2.0.0-rc.1").expect("parse expected")
        );

        for invalid in ["", "   ", "v", "1.2", "not-a-version"] {
            assert!(
                matches!(
                    parse_version(invalid),
                    Err(CoreError::UpdateCheckFailed { .. })
                ),
                "expected UpdateCheckFailed for {invalid:?}"
            );
        }
    }

    #[test]
    fn test_validate_release_url_accepts_valid_and_rejects_unsafe() {
        let valid_urls = [
            "https://github.com/craftportapp/craft-port/releases/tag/v0.4.0",
            "https://github.com/craftportapp/craft-port/releases/latest",
        ];
        for url in valid_urls {
            assert!(
                validate_release_url(url).is_ok(),
                "expected valid URL: {url}"
            );
        }

        let invalid_urls = [
            // Missing suffix
            "https://github.com/craftportapp/craft-port/releases/",
            "https://github.com/craftportapp/craft-port/releases",
            // Path traversal and backslash tricks
            "https://github.com/craftportapp/craft-port/releases/../../other/repo",
            "https://github.com/craftportapp/craft-port/releases/./../other/repo",
            "https://github.com/craftportapp/craft-port/releases/..\\..\\other",
            "https://github.com/craftportapp/craft-port/releases/%2e%2e/other",
            "https://github.com/craftportapp/craft-port/releases/tag/%2E%2E",
            "https://github.com/craftportapp/craft-port/releases/tag/v1%2fother",
            "https://github.com/craftportapp/craft-port/releases/tag/v1%5cother",
            // Scheme, host, port, userinfo, query, fragment
            "http://github.com/craftportapp/craft-port/releases/tag/v0.4.0",
            "https://evil.example/craftportapp/craft-port/releases/tag/v0.4.0",
            "https://github.com:8443/craftportapp/craft-port/releases/tag/v0.4.0",
            "https://user@github.com/craftportapp/craft-port/releases/tag/v0.4.0",
            "https://github.com/craftportapp/craft-port/releases/tag/v0.4.0?next=evil",
            "https://github.com/craftportapp/craft-port/releases/tag/v0.4.0#frag",
            // Whitespace and control characters
            "https://github.com/craftportapp/craft-port/releases/tag/v0.4.0 ",
            "https://github.com/\ncraftportapp/craft-port/releases/tag/v0.4.0",
            "https://github.com/craftportapp/craft-port/releases/tag/v0.4.0\x00",
        ];
        for url in invalid_urls {
            assert!(
                matches!(
                    validate_release_url(url),
                    Err(CoreError::InvalidUpdateUrl { .. })
                ),
                "expected InvalidUpdateUrl for {url:?}"
            );
        }
    }

    #[test]
    fn test_update_cache_state_newer_release() {
        let current = semver::Version::new(0, 3, 0);
        let valid_url = "https://github.com/craftportapp/craft-port/releases/tag/v0.4.0";

        let newer = UpdateCacheState {
            etag: Some("\"etag-1\"".to_string()),
            latest_version: Some("v0.4.0".to_string()),
            release_url: Some(valid_url.to_string()),
        };
        assert_eq!(
            newer.newer_release(&current),
            Some(ReleaseInfo {
                version: "0.4.0".to_string(),
                url: valid_url.to_string(),
            })
        );

        let same = UpdateCacheState {
            latest_version: Some("0.3.0".to_string()),
            release_url: Some(valid_url.to_string()),
            ..Default::default()
        };
        assert_eq!(same.newer_release(&current), None);

        let older = UpdateCacheState {
            latest_version: Some("0.2.9".to_string()),
            release_url: Some(valid_url.to_string()),
            ..Default::default()
        };
        assert_eq!(older.newer_release(&current), None);

        let prerelease = UpdateCacheState {
            latest_version: Some("0.4.0-rc.1".to_string()),
            release_url: Some(valid_url.to_string()),
            ..Default::default()
        };
        assert_eq!(prerelease.newer_release(&current), None);

        let tampered_url = UpdateCacheState {
            latest_version: Some("0.4.0".to_string()),
            release_url: Some(
                "https://github.com/craftportapp/craft-port/releases/../../evil".to_string(),
            ),
            ..Default::default()
        };
        assert_eq!(tampered_url.newer_release(&current), None);

        let invalid_version = UpdateCacheState {
            latest_version: Some("bad-ver".to_string()),
            release_url: Some(valid_url.to_string()),
            ..Default::default()
        };
        assert_eq!(invalid_version.newer_release(&current), None);
    }

    #[tokio::test]
    async fn test_read_bounded_body_accepts_and_enforces_limit() {
        let client = test_http_client();

        // 1. Small body succeeds (standard HTTP via wiremock)
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/small"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"hello".to_vec()))
            .expect(1)
            .mount(&server)
            .await;
        let resp1 = client
            .get(format!("{}/small", server.uri()))
            .send()
            .await
            .expect("send small request");
        assert_eq!(
            read_bounded_body(resp1).await.expect("read small body"),
            b"hello"
        );

        // 2. Content-Length exceeding MAX_RESPONSE_BYTES fails early
        let oversized_len = MAX_RESPONSE_BYTES + 1;
        let oversized_cl_resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {oversized_len}\r\nConnection: close\r\n\r\n"
        )
        .into_bytes();
        // 3. Chunked stream without Content-Length exceeding MAX_RESPONSE_BYTES fails mid-stream
        let half = MAX_RESPONSE_BYTES / 2 + 128;
        let chunk_payload = vec![b'a'; half];
        let mut chunked_resp =
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n".to_vec();
        for _ in 0..2 {
            chunked_resp.extend_from_slice(format!("{half:x}\r\n").as_bytes());
            chunked_resp.extend_from_slice(&chunk_payload);
            chunked_resp.extend_from_slice(b"\r\n");
        }
        chunked_resp.extend_from_slice(b"0\r\n\r\n");

        let (raw_url, raw_server) =
            spawn_raw_framing_server(vec![oversized_cl_resp, chunked_resp]).await;

        let resp2 = client
            .get(&raw_url)
            .send()
            .await
            .expect("send oversized content-length request");
        assert!(matches!(
            read_bounded_body(resp2).await,
            Err(CoreError::UpdateCheckFailed { .. })
        ));

        let resp3 = client
            .get(&raw_url)
            .send()
            .await
            .expect("send chunked request");
        assert!(matches!(
            read_bounded_body(resp3).await,
            Err(CoreError::UpdateCheckFailed { .. })
        ));

        let _ = raw_server.await;
    }

    #[tokio::test]
    async fn test_check_for_updates_uses_fresh_cache_without_network() {
        let temp = TempDirGuard::create_in_temp("update_fresh_cache").expect("create temp dir");
        let cache_path = temp.path().join("update-check.json");

        let state = UpdateCacheState {
            etag: Some("\"etag-fresh\"".to_string()),
            latest_version: Some("0.5.0".to_string()),
            release_url: Some(
                "https://github.com/craftportapp/craft-port/releases/tag/v0.5.0".to_string(),
            ),
        };
        DiskCached::new(state, CHECK_TTL)
            .expect("create cache")
            .save_to_file(&cache_path)
            .expect("save cache");

        let result = check_for_updates_with(
            &test_http_client(),
            &cache_path,
            "0.3.0",
            "http://127.0.0.1:9/unused",
        )
        .await
        .expect("should load fresh cache without network");

        assert_eq!(
            result,
            Some(ReleaseInfo {
                version: "0.5.0".to_string(),
                url: "https://github.com/craftportapp/craft-port/releases/tag/v0.5.0".to_string(),
            })
        );
    }

    #[tokio::test]
    async fn test_check_for_updates_expired_cache_304_refreshes_ttl_and_etag() {
        let temp = TempDirGuard::create_in_temp("update_304").expect("create temp dir");
        let cache_path = temp.path().join("update-check.json");

        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time")
            .as_secs();
        let expired = DiskCached {
            cached_at: now.saturating_sub(CHECK_TTL.as_secs() + 60),
            ttl_secs: CHECK_TTL.as_secs(),
            data: UpdateCacheState {
                etag: Some("\"etag-old\"".to_string()),
                latest_version: Some("0.4.0".to_string()),
                release_url: Some(
                    "https://github.com/craftportapp/craft-port/releases/tag/v0.4.0".to_string(),
                ),
            },
        };
        expired
            .save_to_file(&cache_path)
            .expect("save expired cache");

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/repos/craftportapp/craft-port/releases/latest"))
            .and(header("if-none-match", "\"etag-old\""))
            .and(header("accept", "application/vnd.github+json"))
            .and(header("x-github-api-version", "2022-11-28"))
            .respond_with(ResponseTemplate::new(304).insert_header("ETag", "\"etag-new\""))
            .expect(1)
            .mount(&server)
            .await;
        let url = format!(
            "{}/repos/craftportapp/craft-port/releases/latest",
            server.uri()
        );

        let result = check_for_updates_with(&test_http_client(), &cache_path, "0.3.0", &url)
            .await
            .expect("304 should succeed using cached release info");

        assert_eq!(
            result,
            Some(ReleaseInfo {
                version: "0.4.0".to_string(),
                url: "https://github.com/craftportapp/craft-port/releases/tag/v0.4.0".to_string(),
            })
        );

        let reloaded = DiskCached::<UpdateCacheState>::load_from_file(&cache_path)
            .expect("load refreshed cache");
        assert!(reloaded.is_fresh().expect("check freshness"));
        assert_eq!(reloaded.data.etag.as_deref(), Some("\"etag-new\""));
    }

    #[tokio::test]
    async fn test_check_for_updates_200_updates_cache_and_clears_on_prerelease_or_draft() {
        let temp = TempDirGuard::create_in_temp("update_200").expect("create temp dir");
        let cache_path = temp.path().join("update-check.json");

        let release_json = serde_json::json!({
            "tag_name": "v0.4.0",
            "html_url": "https://github.com/craftportapp/craft-port/releases/tag/v0.4.0",
            "draft": false,
            "prerelease": false
        });
        let prerelease_json = serde_json::json!({
            "tag_name": "v0.5.0-rc.1",
            "html_url": "https://github.com/craftportapp/craft-port/releases/tag/v0.5.0-rc.1",
            "draft": false,
            "prerelease": true
        });

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/repos/craftportapp/craft-port/releases/latest"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("ETag", "\"etag-v4\"")
                    .set_body_json(&release_json),
            )
            .up_to_n_times(1)
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/repos/craftportapp/craft-port/releases/latest"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("ETag", "\"etag-rc\"")
                    .set_body_json(&prerelease_json),
            )
            .expect(1)
            .mount(&server)
            .await;

        let url = format!(
            "{}/repos/craftportapp/craft-port/releases/latest",
            server.uri()
        );
        let client = test_http_client();

        // First call caches stable release v0.4.0
        let first = check_for_updates_with(&client, &cache_path, "0.3.0", &url)
            .await
            .expect("stable release check succeeds");
        assert_eq!(
            first,
            Some(ReleaseInfo {
                version: "0.4.0".to_string(),
                url: "https://github.com/craftportapp/craft-port/releases/tag/v0.4.0".to_string(),
            })
        );

        // Expire cache manually and verify prerelease clears cached version
        let mut cached =
            DiskCached::<UpdateCacheState>::load_from_file(&cache_path).expect("load saved cache");
        cached.cached_at = 0;
        cached.save_to_file(&cache_path).expect("expire cache");

        let second = check_for_updates_with(&client, &cache_path, "0.3.0", &url)
            .await
            .expect("prerelease check succeeds with None");
        assert_eq!(second, None);

        let reloaded =
            DiskCached::<UpdateCacheState>::load_from_file(&cache_path).expect("reload cache");
        assert_eq!(reloaded.data.etag.as_deref(), Some("\"etag-rc\""));
        assert_eq!(reloaded.data.latest_version, None);
        assert_eq!(reloaded.data.release_url, None);
    }

    #[tokio::test]
    async fn test_check_for_updates_handles_http_error_and_invalid_url() {
        let temp = TempDirGuard::create_in_temp("update_errors").expect("create temp dir");
        let cache_path = temp.path().join("update-check.json");

        let bad_url_json = serde_json::json!({
            "tag_name": "v0.4.0",
            "html_url": "https://github.com/craftportapp/craft-port/releases/../../evil/repo",
            "draft": false,
            "prerelease": false
        });

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/repos/craftportapp/craft-port/releases/latest"))
            .respond_with(ResponseTemplate::new(503))
            .up_to_n_times(1)
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/repos/craftportapp/craft-port/releases/latest"))
            .respond_with(ResponseTemplate::new(200).set_body_json(&bad_url_json))
            .expect(1)
            .mount(&server)
            .await;

        let url = format!(
            "{}/repos/craftportapp/craft-port/releases/latest",
            server.uri()
        );
        let client = test_http_client();

        let err1 = check_for_updates_with(&client, &cache_path, "0.3.0", &url)
            .await
            .expect_err("HTTP 503 should error");
        assert!(matches!(err1, CoreError::UpdateCheckFailed { .. }));

        let err2 = check_for_updates_with(&client, &cache_path, "0.3.0", &url)
            .await
            .expect_err("traversal html_url should error");
        assert!(matches!(err2, CoreError::InvalidUpdateUrl { .. }));
    }
}
