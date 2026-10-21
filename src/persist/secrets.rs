//! The only keychain accessor (FR-008).
//!
//! Secrets live in the operating-system keychain under service `rustmission`
//! and an account string that names what the secret belongs to: a daemon
//! password is `server:<server-id>` and a tracker API key is
//! `indexer:<indexer-id>`. The settings document has no field for either, so
//! a secret cannot reach it.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// Keychain access, behind a trait so tests use a fake.
pub trait SecretStore: Send + Sync {
    /// Read the secret stored under an account string.
    fn get(&self, account: &str) -> Option<String>;
    /// Store or replace the secret stored under an account string.
    fn set(&self, account: &str, secret: &str) -> Result<(), String>;
    /// Delete the secret stored under an account string.
    fn delete(&self, account: &str) -> Result<(), String>;
}

/// The keychain service name.
pub const SERVICE: &str = "rustmission";

/// The keychain account for a Transmission server id.
pub fn account(server_id: &str) -> String {
    format!("server:{server_id}")
}

/// The keychain account for a Torznab indexer id.
pub fn indexer_account(indexer_id: &str) -> String {
    format!("indexer:{indexer_id}")
}

/// The real keychain-backed store.
#[derive(Debug, Default, Clone, Copy)]
pub struct KeyringStore;

impl KeyringStore {
    /// Build a store. The platform backend initializes lazily on first use.
    pub fn new() -> Self {
        Self
    }

    /// Whether the platform keychain is usable on this machine.
    pub fn is_available() -> bool {
        keyring::Entry::store_status().is_ok()
    }
}

impl SecretStore for KeyringStore {
    fn get(&self, account: &str) -> Option<String> {
        let entry = keyring::Entry::new(SERVICE, account).ok()?;
        entry.get_password().ok()
    }

    fn set(&self, account: &str, secret: &str) -> Result<(), String> {
        let entry = keyring::Entry::new(SERVICE, account).map_err(|error| error.to_string())?;
        entry
            .set_password(secret)
            .map_err(|error| error.to_string())
    }

    fn delete(&self, account: &str) -> Result<(), String> {
        let entry = keyring::Entry::new(SERVICE, account).map_err(|error| error.to_string())?;
        match entry.delete_credential() {
            Ok(()) => Ok(()),
            Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}

/// An in-memory store used by tests and by platforms without a keychain.
#[derive(Debug, Default, Clone)]
pub struct MemorySecretStore {
    entries: Arc<Mutex<BTreeMap<String, String>>>,
}

impl MemorySecretStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }
}

impl SecretStore for MemorySecretStore {
    fn get(&self, account: &str) -> Option<String> {
        self.entries
            .lock()
            .ok()
            .and_then(|guard| guard.get(account).cloned())
    }

    fn set(&self, account: &str, secret: &str) -> Result<(), String> {
        self.entries
            .lock()
            .map_err(|error| error.to_string())?
            .insert(account.to_string(), secret.to_string());
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), String> {
        self.entries
            .lock()
            .map_err(|error| error.to_string())?
            .remove(account);
        Ok(())
    }
}
