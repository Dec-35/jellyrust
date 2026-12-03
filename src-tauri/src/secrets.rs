//! Tokens and API keys live in the OS keyring (Secret Service on Linux,
//! reached through the `org.freedesktop.secrets` D-Bus name in the sandbox;
//! Credential Manager on Windows). Never in plaintext config.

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

pub async fn set_token(server_url: &str, user_id: &str, token: &str) -> Result<()> {
    let (acc, token) = (account(server_url, user_id), token.to_owned());
    blocking(move || Entry::new(SERVICE, &acc)?.set_password(&token)).await
}

pub async fn get_token(server_url: &str, user_id: &str) -> Result<Option<String>> {
    let acc = account(server_url, user_id);
    blocking(move || match Entry::new(SERVICE, &acc)?.get_password() {
        Ok(t) => Ok(Some(t)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e),
    })
    .await
}

pub async fn delete_token(server_url: &str, user_id: &str) -> Result<()> {
    let acc = account(server_url, user_id);
    blocking(move || match Entry::new(SERVICE, &acc)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e),
    })
    .await
}
