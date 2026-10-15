//! The only keychain accessor (FR-008).
//!
//! Passwords live in the operating-system keychain under service
//! `rustmission` and account `server:<server-id>`. The settings document has
//! no password field, so a password cannot reach it.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// Keychain access, behind a trait so tests use a fake.
pub trait SecretStore: Send + Sync {
    /// Read the password for a server id.
    fn get(&self, server_id: &str) -> Option<String>;
    /// Store or replace the password for a server id.
    fn set(&self, server_id: &str, password: &str) -> Result<(), String>;
    /// Delete the password for a server id.
    fn delete(&self, server_id: &str) -> Result<(), String>;
}

/// The keychain service name.
pub const SERVICE: &str = "rustmission";

/// The keychain account for a server id.
pub fn account(server_id: &str) -> String {
    format!("server:{server_id}")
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
    fn get(&self, server_id: &str) -> Option<String> {
        let entry = keyring::Entry::new(SERVICE, &account(server_id)).ok()?;
        entry.get_password().ok()
    }

    fn set(&self, server_id: &str, password: &str) -> Result<(), String> {
        let entry =
            keyring::Entry::new(SERVICE, &account(server_id)).map_err(|error| error.to_string())?;
        entry
            .set_password(password)
            .map_err(|error| error.to_string())
    }

    fn delete(&self, server_id: &str) -> Result<(), String> {
        let entry =
            keyring::Entry::new(SERVICE, &account(server_id)).map_err(|error| error.to_string())?;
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
    fn get(&self, server_id: &str) -> Option<String> {
        self.entries
            .lock()
            .ok()
            .and_then(|guard| guard.get(server_id).cloned())
    }

    fn set(&self, server_id: &str, password: &str) -> Result<(), String> {
        self.entries
            .lock()
            .map_err(|error| error.to_string())?
            .insert(server_id.to_string(), password.to_string());
        Ok(())
    }

    fn delete(&self, server_id: &str) -> Result<(), String> {
        self.entries
            .lock()
            .map_err(|error| error.to_string())?
            .remove(server_id);
        Ok(())
    }
}
