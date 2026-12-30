// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

pub mod client;
pub mod pkce;
pub mod session;
pub mod types;

use craftport_common::keyring::CachedSecret;

pub use types::{MicrosoftLoginResult, MicrosoftRefreshResult};

use crate::{
    Account, AuthError, Result,
    microsoft::{
        client::{
            exchange_msa_for_xbox_token, exchange_xbox_token_for_xsts_token,
            exchange_xsts_for_minecraft_token, fetch_minecraft_profile, refresh_ms_token,
        },
        session::MicrosoftLoginSession,
        types::*,
    },
};

const DEFAULT_CLIENT_ID: Option<&'static str> = option_env!("CLIENT_ID");

pub static CLIENT_ID: CachedSecret = CachedSecret::new(
    "Craft Port (Microsoft Client ID)",
    "kind",
    "microsoft-client-id",
    "CLIENT_ID",
    DEFAULT_CLIENT_ID,
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginStage {
    WaitingCallback,
    ExchangingMicrosoftToken,
    AuthenticatingXbox,
    AuthenticatingXsts,
    AuthenticatingMinecraft,
    FetchingProfile,
}

pub struct MicrosoftAuth;

impl MicrosoftAuth {
    /// Perform the login operation; the caller must first create a session and open the browser.
    pub async fn login(
        session: MicrosoftLoginSession,
        client: &reqwest::Client,
    ) -> Result<MicrosoftLoginResult> {
        Self::login_with_progress(session, client, |_| {}).await
    }

    pub async fn login_with_progress(
        session: MicrosoftLoginSession,
        client: &reqwest::Client,
        mut on_stage: impl FnMut(LoginStage),
    ) -> Result<MicrosoftLoginResult> {
        // What a terrible company!
        // It’s comparable to the Journey to the West.

        on_stage(LoginStage::WaitingCallback);
        let code = session.wait_for_callback().await?;

        on_stage(LoginStage::ExchangingMicrosoftToken);
        let ms_token = session
            .exchange_code_for_ms_token(client, MICROSOFT_OAUTH_TOKEN_URL, &code)
            .await?;

        on_stage(LoginStage::AuthenticatingXbox);
        let xbox_token =
            exchange_msa_for_xbox_token(client, XBOXLIVE_AUTHORIZE_URL, &ms_token.access_token)
                .await?;

        on_stage(LoginStage::AuthenticatingXsts);
        let xsts_token =
            exchange_xbox_token_for_xsts_token(client, XSTS_AUTHORIZE_URL, &xbox_token.token)
                .await?;

        let uhs = xsts_token
            .display_claims
            .xui
            .into_iter()
            .next()
            .map(|x| x.uhs)
            .ok_or_else(|| AuthError::TokenRequestFailed {
                status: 200,
                message: "Missing 'uhs' in Xbox Live response".into(),
            })?;

        on_stage(LoginStage::AuthenticatingMinecraft);
        let minecraft_token =
            exchange_xsts_for_minecraft_token(client, MINECRAFT_LOGIN_URL, &uhs, &xsts_token.token)
                .await?;

        on_stage(LoginStage::FetchingProfile);
        let profile =
            fetch_minecraft_profile(client, MINECRAFT_PROFILE_URL, &minecraft_token.access_token)
                .await?;

        let skin_url = profile.active_skin_url();

        let account = Account::new_microsoft(profile.name, profile.id, skin_url)?;

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        let expires_at = now.saturating_add(minecraft_token.expires_in as i64);

        let tokens = MicrosoftTokenBundle {
            refresh_token: ms_token.refresh_token.unwrap_or_default(),
            access_token: minecraft_token.access_token,
            expires_at,
        };

        Ok(MicrosoftLoginResult { account, tokens })
    }

    pub async fn refresh(
        client: &reqwest::Client,
        client_id: &str,
        old_refresh_token: &str,
    ) -> Result<MicrosoftRefreshResult> {
        let ms_token = refresh_ms_token(
            client,
            MICROSOFT_OAUTH_TOKEN_URL,
            client_id,
            old_refresh_token,
        )
        .await?;

        let new_refresh_token = ms_token
            .refresh_token
            .unwrap_or_else(|| old_refresh_token.to_string());

        let xbox_token =
            exchange_msa_for_xbox_token(client, XBOXLIVE_AUTHORIZE_URL, &ms_token.access_token)
                .await?;

        let xsts_token =
            exchange_xbox_token_for_xsts_token(client, XSTS_AUTHORIZE_URL, &xbox_token.token)
                .await?;

        let uhs = xsts_token
            .display_claims
            .xui
            .into_iter()
            .next()
            .map(|x| x.uhs)
            .ok_or_else(|| AuthError::TokenRequestFailed {
                status: 200,
                message: "Missing 'uhs' in Xbox Live response".into(),
            })?;

        let minecraft_token =
            exchange_xsts_for_minecraft_token(client, MINECRAFT_LOGIN_URL, &uhs, &xsts_token.token)
                .await?;

        let profile =
            fetch_minecraft_profile(client, MINECRAFT_PROFILE_URL, &minecraft_token.access_token)
                .await?;

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        let expires_at = now.saturating_add(minecraft_token.expires_in as i64);

        let tokens = MicrosoftTokenBundle {
            refresh_token: new_refresh_token,
            access_token: minecraft_token.access_token,
            expires_at,
        };

        let skin_url = profile.active_skin_url();
        Ok(MicrosoftRefreshResult {
            tokens,
            username: profile.name,
            uuid: profile.id,
            skin_url,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use craftport_common::test_util::TempEnv;

    #[test]
    fn test_client_id_resolution() {
        let mut env = TempEnv::lock_blocking();

        env.set("CLIENT_ID", "  custom-client-id \n");
        assert_eq!(CLIENT_ID.resolve().as_deref(), Some("custom-client-id"));

        let compile_time_fallback = DEFAULT_CLIENT_ID
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .map(str::to_string);
        assert!(compile_time_fallback.is_some());

        env.set("CLIENT_ID", "   \t\n ");
        assert_eq!(CLIENT_ID.resolve(), compile_time_fallback);

        env.remove("CLIENT_ID");
        assert_eq!(CLIENT_ID.resolve(), compile_time_fallback);
    }

    #[tokio::test]
    async fn test_login_with_progress_reports_waiting_stage_and_propagates_callback_errors() {
        use tokio::io::AsyncWriteExt;
        use tokio::net::TcpStream;

        let client = craftport_common::test_util::test_http_client();

        // OAuth error callback should fire WaitingCallback and propagate OAuthCallbackError.
        let session = MicrosoftLoginSession::start("dummy_client_id")
            .await
            .expect("session should start");
        let port = session
            .listener
            .local_addr()
            .expect("listener should have local addr")
            .port();

        let err_client = tokio::spawn(async move {
            let mut stream = TcpStream::connect(format!("127.0.0.1:{port}"))
                .await
                .expect("should connect to callback listener");
            let req = "GET /callback?error=access_denied&error_description=User+cancelled HTTP/1.1\r\nHost: localhost\r\n\r\n";
            let _ = stream.write_all(req.as_bytes()).await;
        });

        let mut stages = Vec::new();
        let err = MicrosoftAuth::login_with_progress(session, &client, |stage| {
            stages.push(stage);
        })
        .await
        .expect_err("error callback must fail login");
        err_client
            .await
            .expect("callback client task should finish");

        assert_eq!(stages, vec![LoginStage::WaitingCallback]);
        assert!(
            matches!(err, AuthError::OAuthCallbackError { ref error, .. } if error == "access_denied"),
            "expected OAuthCallbackError(access_denied), got: {err:?}"
        );

        // State mismatch callback should fire WaitingCallback and propagate StateMismatch.
        let session = MicrosoftLoginSession::start("dummy_client_id")
            .await
            .expect("session should start");
        let port = session
            .listener
            .local_addr()
            .expect("listener should have local addr")
            .port();

        let mismatch_client = tokio::spawn(async move {
            let mut stream = TcpStream::connect(format!("127.0.0.1:{port}"))
                .await
                .expect("should connect to callback listener");
            let req = "GET /callback?code=mock_code&state=wrong_state HTTP/1.1\r\nHost: localhost\r\n\r\n";
            let _ = stream.write_all(req.as_bytes()).await;
        });

        let mut stages = Vec::new();
        let err = MicrosoftAuth::login_with_progress(session, &client, |stage| {
            stages.push(stage);
        })
        .await
        .expect_err("state mismatch must fail login");
        mismatch_client
            .await
            .expect("callback client task should finish");

        assert_eq!(stages, vec![LoginStage::WaitingCallback]);
        assert!(
            matches!(err, AuthError::StateMismatch),
            "expected StateMismatch, got: {err:?}"
        );
    }
}
