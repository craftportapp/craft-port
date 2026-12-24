// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::Duration;

use tracing::error;

const USER_AGENT: &str = concat!(
    "Mozilla/5.0 (X11; Linux x86_64) CraftPort/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/craftportapp/craft-port)"
);

pub fn build_client() -> reqwest::Client {
    // Network client
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(10))
        // Timeout after 30s of inactivity (read timeout, not total download duration)
        .read_timeout(Duration::from_secs(30))
        // Set larger initial window sizes directly
        .http2_initial_stream_window_size(Some(2 * 1024 * 1024))
        .http2_initial_connection_window_size(Some(8 * 1024 * 1024))
        // Send keep-alive pings to prevent idle connection drops and reconnects
        .http2_keep_alive_interval(Some(Duration::from_secs(20)))
        .pool_max_idle_per_host(32)
        // Disable Nagle's algorithm; don't hold back my packets
        .tcp_nodelay(true)
        .build()
        .unwrap_or_else(|err| {
            error!("Failed to build custom HTTP client, using default: {err}");
            reqwest::Client::new()
        })
}

pub fn build_bulk_client() -> reqwest::Client {
    // Dedicated HTTP/1.1 client for large files so concurrent downloads open
    // independent TCP connections instead of sharing a single HTTP/2 connection.
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .http1_only()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(30))
        .pool_max_idle_per_host(32)
        .tcp_nodelay(true)
        .no_gzip()
        .build()
        .unwrap_or_else(|err| {
            error!("Failed to build bulk HTTP client, falling back to default client: {err}");
            reqwest::Client::new()
        })
}
