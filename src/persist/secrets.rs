//! The only keychain accessor (FR-008).
//!
//! Secrets live in the operating-system keychain under service `rustmission`
//! and an account string that names what the secret belongs to: a daemon
//! password is `server:<server-id>` and a tracker API key is
//! `indexer:<indexer-id>`. The settings document has no field for either, so
//! a secret cannot reach it.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

/// Keychain access, behind a trait so tests use a fake.
pub trait SecretStore: Send + Sync {
    /// Read the secret stored under an account string.
    fn get(&self, account: &str) -> Option<String>;
    /// Read the secret, distinguishing a missing entry from a denied read.
    fn try_get(&self, account: &str) -> Result<Option<String>, String> {
        Ok(self.get(account))
    }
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

/// The keychain account shared by the indexers behind one Prowlarr host.
pub fn indexer_group_account(base_url: &str) -> String {
    format!("indexer-group:{base_url}")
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
        self.try_get(account).ok().flatten()
    }

    fn try_get(&self, account: &str) -> Result<Option<String>, String> {
        let entry = keyring::Entry::new(SERVICE, account).map_err(|error| error.to_string())?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(error.to_string()),
        }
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

/// A process-scoped cache over another store.
///
/// The indexer worker asks for the same credentials on every refresh and
/// search. Reading the system keychain each time re-raises its access dialog,
/// so a successful read is remembered here until this process writes or deletes
/// the same account.
#[derive(Debug)]
pub struct CachedSecretStore<S> {
    inner: S,
    cache: Mutex<HashMap<String, Option<String>>>,
}

impl<S: SecretStore> CachedSecretStore<S> {
    /// Wrap a store with an empty cache.
    pub fn new(inner: S) -> Self {
        Self {
            inner,
            cache: Mutex::new(HashMap::new()),
        }
    }
}

impl<S: SecretStore> SecretStore for CachedSecretStore<S> {
    fn get(&self, account: &str) -> Option<String> {
        self.try_get(account).ok().flatten()
    }

    fn try_get(&self, account: &str) -> Result<Option<String>, String> {
        if let Some(cached) = self
            .cache
            .lock()
            .ok()
            .and_then(|cache| cache.get(account).cloned())
        {
            return Ok(cached);
        }
        let value = self.inner.try_get(account)?;
        if let Ok(mut cache) = self.cache.lock() {
            cache.insert(account.to_string(), value.clone());
        }
        Ok(value)
    }

    fn set(&self, account: &str, secret: &str) -> Result<(), String> {
        self.inner.set(account, secret)?;
        if let Ok(mut cache) = self.cache.lock() {
            cache.insert(account.to_string(), Some(secret.to_string()));
        }
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), String> {
        self.inner.delete(account)?;
        if let Ok(mut cache) = self.cache.lock() {
            cache.insert(account.to_string(), None);
        }
        Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Clone)]
    struct CountingStore {
        inner: MemorySecretStore,
        reads: Arc<AtomicUsize>,
    }

    impl SecretStore for CountingStore {
        fn get(&self, account: &str) -> Option<String> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            self.inner.get(account)
        }

        fn set(&self, account: &str, secret: &str) -> Result<(), String> {
            self.inner.set(account, secret)
        }

        fn delete(&self, account: &str) -> Result<(), String> {
            self.inner.delete(account)
        }
    }

    #[test]
    fn a_cached_read_hits_the_inner_store_once() {
        let inner = CountingStore {
            inner: MemorySecretStore::default(),
            reads: Arc::new(AtomicUsize::new(0)),
        };
        inner
            .set(&indexer_account("one"), "key-one")
            .expect("stored");
        let cache = CachedSecretStore::new(inner.clone());

        assert_eq!(
            cache.get(&indexer_account("one")).as_deref(),
            Some("key-one")
        );
        assert_eq!(
            cache.get(&indexer_account("one")).as_deref(),
            Some("key-one")
        );
        assert_eq!(inner.reads.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_write_or_delete_replaces_the_cached_value() {
        let inner = CountingStore {
            inner: MemorySecretStore::default(),
            reads: Arc::new(AtomicUsize::new(0)),
        };
        let cache = CachedSecretStore::new(inner.clone());
        cache.set(&indexer_account("one"), "first").expect("stored");
        assert_eq!(cache.get(&indexer_account("one")).as_deref(), Some("first"));

        cache
            .set(&indexer_account("one"), "second")
            .expect("stored");
        assert_eq!(
            cache.get(&indexer_account("one")).as_deref(),
            Some("second")
        );

        cache.delete(&indexer_account("one")).expect("deleted");
        assert_eq!(cache.get(&indexer_account("one")), None);
        assert_eq!(inner.reads.load(Ordering::SeqCst), 0);
    }
}
