// SPDX-FileCopyrightText: 2027 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

use security_framework::passwords::{
    PasswordOptions, delete_generic_password, generic_password, set_generic_password,
};

use crate::{KeyringError, keyring::SERVICE_NAME};

/// The `errSecItemNotFound` error code from Apple's `SecBase.h`.
const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;

fn account_key(attr_key: &str, attr_val: &str) -> String {
    format!("{attr_key}:{attr_val}")
}

pub async fn set_secret(
    _label: &str,
    attr_key: &str,
    attr_val: &str,
    secret: &str,
) -> Result<(), KeyringError> {
    let account = account_key(attr_key, attr_val);
    let secret = secret.as_bytes().to_vec();

    // Synchronous calls will block when a dialog pops up.
    tokio::task::spawn_blocking(move || {
        set_generic_password(SERVICE_NAME, &account, &secret).map_err(KeyringError::from)
    })
    .await?
}

pub async fn get_secret(attr_key: &str, attr_val: &str) -> Result<Option<Vec<u8>>, KeyringError> {
    let account = account_key(attr_key, attr_val);
    tokio::task::spawn_blocking(move || {
        match generic_password(PasswordOptions::new_generic_password(
            SERVICE_NAME,
            &account,
        )) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(err) if err.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(None),
            Err(err) => Err(KeyringError::from(err)),
        }
    })
    .await?
}

pub async fn delete_secret(attr_key: &str, attr_val: &str) -> Result<(), KeyringError> {
    let account = account_key(attr_key, attr_val);

    tokio::task::spawn_blocking(
        move || match delete_generic_password(SERVICE_NAME, &account) {
            Ok(()) => Ok(()),
            Err(err) if err.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(()),
            Err(err) => Err(KeyringError::from(err)),
        },
    )
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_account_key_formatting() {
        assert_eq!(
            account_key("account_uuid", "550e8400-e29b-41d4-a716-446655440000"),
            "account_uuid:550e8400-e29b-41d4-a716-446655440000"
        );
        assert_eq!(
            account_key("kind", "curseforge-api-key"),
            "kind:curseforge-api-key"
        );
    }

    #[test]
    fn test_keyring_error_from_security_framework_and_display() {
        let sec_err = security_framework::base::Error::from_code(ERR_SEC_ITEM_NOT_FOUND);
        let expected = sec_err.to_string();
        let err = KeyringError::from(sec_err);
        assert_eq!(err.to_string(), expected);
    }
}
