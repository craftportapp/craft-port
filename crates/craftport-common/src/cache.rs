// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;

use thiserror::Error;

pub mod disk;
pub mod memory;

#[derive(Debug, Error)]
pub enum CacheError {
    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),

    #[error("Failed to parse JSON: {0}")]
    Json(#[from] serde_json::Error),

    #[error("I/O error at path '{path}': {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("System clock error: {0}")]
    SystemTime(#[from] std::time::SystemTimeError),

    #[error("SHA-1 mismatch for '{target}': expected {expected}, actual {actual}")]
    HashMismatch {
        target: String,
        expected: String,
        actual: String,
    },
}

pub type Result<T> = std::result::Result<T, CacheError>;

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::*;

    #[test]
    fn test_cache_error_display() {
        let io_err = CacheError::Io {
            path: PathBuf::from("/test/cache.json"),
            source: std::io::Error::new(std::io::ErrorKind::NotFound, "file missing"),
        };
        assert_eq!(
            io_err.to_string(),
            "I/O error at path '/test/cache.json': file missing"
        );

        let json_source = serde_json::from_str::<serde_json::Value>("not json")
            .expect_err("invalid json should fail");
        let json_err: CacheError = json_source.into();
        assert!(json_err.to_string().starts_with("Failed to parse JSON:"));

        let sys_source = UNIX_EPOCH
            .duration_since(UNIX_EPOCH + Duration::from_secs(1))
            .expect_err("earlier timestamp should produce SystemTimeError");
        let sys_err: CacheError = sys_source.into();
        assert!(sys_err.to_string().starts_with("System clock error:"));

        let hash_err = CacheError::HashMismatch {
            target: "1.21.json".to_string(),
            expected: "abcdef".to_string(),
            actual: "123456".to_string(),
        };
        assert_eq!(
            hash_err.to_string(),
            "SHA-1 mismatch for '1.21.json': expected abcdef, actual 123456"
        );
    }
}
