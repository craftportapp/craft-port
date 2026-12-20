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

pub struct MicrosoftAuth;

impl MicrosoftAuth {
    /// Perform the login operation; the caller must first create a session and open the browser.
    pub async fn login(
        session: MicrosoftLoginSession,
        client: &reqwest::Client,
    ) -> Result<MicrosoftLoginResult> {
        // What a terrible company!
        // It’s comparable to the Journey to the West.

        let code = session.wait_for_callback().await?;

        let ms_token = session
            .exchange_code_for_ms_token(client, MICROSOFT_OAUTH_TOKEN_URL, &code)
            .await?;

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
    use std::sync::Mutex;

    use super::*;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    struct EnvGuard {
        key: &'static str,
        original: Option<String>,
    }

    impl EnvGuard {
        fn set(key: &'static str, val: &str) -> Self {
            let original = std::env::var(key).ok();
            // SAFETY: Tests serialize access via ENV_LOCK to avoid concurrent env modification.
            unsafe {
                std::env::set_var(key, val);
            }
            Self { key, original }
        }

        fn remove(key: &'static str) -> Self {
            let original = std::env::var(key).ok();
            // SAFETY: Tests serialize access via ENV_LOCK to avoid concurrent env modification.
            unsafe {
                std::env::remove_var(key);
            }
            Self { key, original }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            // SAFETY: Tests serialize access via ENV_LOCK to avoid concurrent env modification.
            unsafe {
                match &self.original {
                    Some(val) => std::env::set_var(self.key, val),
                    None => std::env::remove_var(self.key),
                }
            }
        }
    }

    #[test]
    fn test_client_id_resolution() {
        let _lock = ENV_LOCK.lock().expect("lock CLIENT_ID env mutex");

        {
            let _guard = EnvGuard::set("CLIENT_ID", "  custom-client-id \n");
            assert_eq!(CLIENT_ID.resolve().as_deref(), Some("custom-client-id"));
        }

        let compile_time_fallback = DEFAULT_CLIENT_ID
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .map(str::to_string);
        assert!(compile_time_fallback.is_some());

        {
            let _guard = EnvGuard::set("CLIENT_ID", "   \t\n ");
            assert_eq!(CLIENT_ID.resolve(), compile_time_fallback);
        }

        {
            let _guard = EnvGuard::remove("CLIENT_ID");
            assert_eq!(CLIENT_ID.resolve(), compile_time_fallback);
        }
    }
}
