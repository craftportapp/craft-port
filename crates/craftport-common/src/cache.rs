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
