// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::Duration;

use tracing::debug;

pub(crate) async fn download_bytes(
    client: &reqwest::Client,
    url: &str,
    max_bytes: usize,
    timeout: Duration,
) -> Option<Vec<u8>> {
    let mut response = match client.get(url).timeout(timeout).send().await {
        Ok(res) => match res.error_for_status() {
            Ok(res) => res,
            Err(e) => {
                debug!("Failed to download {}: {}", url, e);
                return None;
            }
        },
        Err(e) => {
            debug!("Failed to download {}: {}", url, e);
            return None;
        }
    };

    if let Some(len) = response.content_length()
        && len > max_bytes as u64
    {
        debug!(
            "Failed to download {}: download bytes {} greater than {}",
            url, len, max_bytes
        );
        return None;
    }

    let mut bytes_read: usize = 0;
    let mut buf = Vec::new();

    while let Some(chunk) = response.chunk().await.ok()? {
        bytes_read = bytes_read.saturating_add(chunk.len());

        if bytes_read > max_bytes {
            debug!("Failed to download {}: download size exceeds limit", url);
            return None;
        }

        buf.extend_from_slice(&chunk);
    }

    if buf.is_empty() {
        return None;
    }

    Some(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use craftport_common::test_util::{test_http_client, test_tokio_runtime};
    use relm4::tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn test_download_bytes_success_and_error_cases() {
        let rt = test_tokio_runtime();
        let client = test_http_client();
        let max_bytes = 64usize;

        rt.block_on(async {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/ok"))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(b"hello-bytes".to_vec()))
                .expect(1)
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(path("/404"))
                .respond_with(ResponseTemplate::new(404))
                .expect(1)
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(path("/empty"))
                .respond_with(ResponseTemplate::new(200))
                .expect(1)
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(path("/slow"))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_bytes(b"ok".to_vec())
                        .set_delay(Duration::from_millis(300)),
                )
                .expect(1)
                .mount(&server)
                .await;

            // Raw TCP listener strictly for malformed Content-Length and unbounded stream tests
            let raw_listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind raw framing server");
            let raw_addr = raw_listener.local_addr().expect("get local addr");
            let raw_server = relm4::tokio::spawn(async move {
                for _ in 0..2 {
                    let Ok((mut stream, _)) = raw_listener.accept().await else {
                        break;
                    };
                    let mut buf = [0u8; 1024];
                    let n = stream.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);

                    if req.starts_with("GET /too-large-header ") {
                        let header = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            max_bytes + 1
                        );
                        let _ = stream.write_all(header.as_bytes()).await;
                    } else if req.starts_with("GET /too-large-stream ") {
                        let _ = stream
                            .write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n")
                            .await;
                        let payload = vec![b'a'; max_bytes + 16];
                        let _ = stream.write_all(&payload).await;
                    }
                    let _ = stream.flush().await;
                }
            });

            let base_url = server.uri();
            let timeout = Duration::from_secs(5);
            assert_eq!(
                download_bytes(&client, &format!("{base_url}/ok"), max_bytes, timeout).await,
                Some(b"hello-bytes".to_vec())
            );
            assert_eq!(
                download_bytes(&client, &format!("{base_url}/404"), max_bytes, timeout).await,
                None
            );
            assert_eq!(
                download_bytes(&client, &format!("{base_url}/empty"), max_bytes, timeout).await,
                None
            );
            assert_eq!(
                download_bytes(
                    &client,
                    &format!("http://{raw_addr}/too-large-header"),
                    max_bytes,
                    timeout
                )
                .await,
                None
            );
            assert_eq!(
                download_bytes(
                    &client,
                    &format!("http://{raw_addr}/too-large-stream"),
                    max_bytes,
                    timeout
                )
                .await,
                None
            );
            assert_eq!(
                download_bytes(
                    &client,
                    &format!("{base_url}/slow"),
                    max_bytes,
                    Duration::from_millis(50)
                )
                .await,
                None
            );

            let _ = raw_server.await;
        });
    }
}
