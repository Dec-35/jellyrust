//! Tokens and API keys live in the OS keyring (Secret Service on Linux,
//! reached through the `org.freedesktop.secrets` D-Bus name in the sandbox;
//! Keychain on macOS; Credential Manager on Windows). Never in plaintext config.

use keyring::Entry;

use crate::error::{AppError, Result};

const SERVICE: &str = "fr.akelio.JellyRust";

fn account(server_url: &str, user_id: &str) -> String {
    format!("jellyfin:{user_id}@{server_url}")
}

/// keyring's Secret Service backend blocks, so run it off the async runtime.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> keyring::Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| AppError::Other(e.to_string()))?
        .map_err(AppError::from)
}

async fn set(account: String, secret: String) -> Result<()> {
    blocking(move || Entry::new(SERVICE, &account)?.set_password(&secret)).await
}

async fn get(account: String) -> Result<Option<String>> {
    blocking(move || match Entry::new(SERVICE, &account)?.get_password() {
        Ok(t) => Ok(Some(t)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e),
    })
    .await
}

async fn delete(account: String) -> Result<()> {
    blocking(move || match Entry::new(SERVICE, &account)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e),
    })
    .await
}

pub async fn set_token(server_url: &str, user_id: &str, token: &str) -> Result<()> {
    set(account(server_url, user_id), token.to_owned()).await
}

pub async fn get_token(server_url: &str, user_id: &str) -> Result<Option<String>> {
    get(account(server_url, user_id)).await
}

pub async fn delete_token(server_url: &str, user_id: &str) -> Result<()> {
    delete(account(server_url, user_id)).await
}

/// Service API keys (TMDB, Radarr, Sonarr) by account name; `None` clears.
pub async fn set_api_key(account: &str, key: Option<&str>) -> Result<()> {
    match key {
        Some(k) => set(account.into(), k.to_owned()).await,
        None => delete(account.into()).await,
    }
}

pub async fn get_api_key(account: &str) -> Result<Option<String>> {
    get(account.into()).await
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    /// Writes to the real Keychain, so only run on demand (macOS CI does).
    #[tokio::test]
    #[ignore]
    async fn keychain_round_trip() {
        let account = format!("test:{}", std::process::id());
        set_api_key(&account, Some("secret")).await.unwrap();
        // A fresh lookup: the mock store keyring falls back to would forget it.
        assert_eq!(get_api_key(&account).await.unwrap().as_deref(), Some("secret"));
        set_api_key(&account, None).await.unwrap();
        assert_eq!(get_api_key(&account).await.unwrap(), None);
    }
}
