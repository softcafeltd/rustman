use std::collections::HashMap;
use std::fmt;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use chacha20poly1305::aead::{Aead, Generate, Key, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
pub use zeroize::Zeroizing;

use rustman_core::domain::collection::SavedRequest;
use rustman_core::domain::model::AuthSettings;
use rustman_core::domain::variable::Variable;
use rustman_core::secrets::{auth_credentials, request_credentials, variable_credentials};

use crate::error::{DbError, atomically};
use crate::{collections, environments, globals, groups, proxy_rules, requests};

pub const SEALED_PREFIX: &str = "enc:v1:";

pub const BACKUP_FILE: &str = "rustman.db.pre-vault";

const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 24;
const CHECK_TEXT: &str = "rustman vault key check v1";
const KEYRING_SERVICE: &str = "rustman";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VaultError {
    #[error("the sealed value is not valid base64 or is too short")]
    Malformed,
    #[error("the sealed value does not open with this key")]
    WrongKey,
    #[error("the value could not be sealed")]
    SealFailed,
    #[error("a recovery key is 32 bytes as base64")]
    BadRecoveryKey,
}

pub struct VaultKey(Zeroizing<[u8; KEY_LEN]>);

impl VaultKey {
    pub fn generate() -> Self {
        let key = Key::<XChaCha20Poly1305>::generate();
        let mut bytes = Zeroizing::new([0_u8; KEY_LEN]);
        bytes.copy_from_slice(&key);
        Self(bytes)
    }

    fn from_slice(bytes: &[u8]) -> Result<Self, VaultError> {
        let bytes: [u8; KEY_LEN] = bytes.try_into().map_err(|_| VaultError::BadRecoveryKey)?;
        Ok(Self(Zeroizing::new(bytes)))
    }

    pub fn to_recovery_text(&self) -> Zeroizing<String> {
        Zeroizing::new(BASE64.encode(self.0.as_slice()))
    }

    pub fn from_recovery_text(text: &str) -> Result<Self, VaultError> {
        let bytes = Zeroizing::new(
            BASE64
                .decode(text.trim())
                .map_err(|_| VaultError::BadRecoveryKey)?,
        );
        Self::from_slice(&bytes)
    }

    fn same_as(&self, other: &Self) -> bool {
        self.0.as_slice() == other.0.as_slice()
    }
}

impl fmt::Debug for VaultKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("VaultKey(..)")
    }
}

#[derive(Clone)]
pub struct Vault {
    cipher: Arc<XChaCha20Poly1305>,
}

impl fmt::Debug for Vault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Vault(..)")
    }
}

impl Vault {
    pub fn new(key: &VaultKey) -> Self {
        Self {
            cipher: Arc::new(XChaCha20Poly1305::new(&Key::<XChaCha20Poly1305>::from(
                *key.0,
            ))),
        }
    }

    pub fn seal(&self, plain: &str) -> Result<String, VaultError> {
        let nonce = XNonce::generate();
        let ciphertext = self
            .cipher
            .encrypt(&nonce, plain.as_bytes())
            .map_err(|_| VaultError::SealFailed)?;
        let mut packed = Vec::with_capacity(NONCE_LEN + ciphertext.len());
        packed.extend_from_slice(&nonce);
        packed.extend_from_slice(&ciphertext);
        Ok(format!("{SEALED_PREFIX}{}", BASE64.encode(packed)))
    }

    pub fn unseal(&self, value: &str) -> Result<String, VaultError> {
        let Some(encoded) = value.strip_prefix(SEALED_PREFIX) else {
            return Ok(value.to_owned());
        };
        let packed = BASE64.decode(encoded).map_err(|_| VaultError::Malformed)?;
        if packed.len() < NONCE_LEN {
            return Err(VaultError::Malformed);
        }
        let (nonce, ciphertext) = packed.split_at(NONCE_LEN);
        let nonce = XNonce::try_from(nonce).map_err(|_| VaultError::Malformed)?;
        let plain = self
            .cipher
            .decrypt(&nonce, ciphertext)
            .map_err(|_| VaultError::WrongKey)?;
        String::from_utf8(plain).map_err(|_| VaultError::Malformed)
    }
}

pub fn is_sealed(value: &str) -> bool {
    value.starts_with(SEALED_PREFIX)
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct KeyStoreError(pub String);

pub trait KeyStore: Send + Sync {
    fn describe(&self) -> String;
    fn read(&self) -> Result<Option<VaultKey>, KeyStoreError>;
    fn write(&self, key: &VaultKey) -> Result<(), KeyStoreError>;
}

pub struct OsKeyring {
    entry: keyring::Entry,
}

impl OsKeyring {
    pub fn for_data_dir(data_dir: &Path) -> Result<Self, KeyStoreError> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, &account_for(data_dir))
            .map_err(|e| KeyStoreError(e.to_string()))?;
        Ok(Self { entry })
    }
}

pub(crate) fn account_for(data_dir: &Path) -> String {
    let path = std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    let digest = Sha256::digest(path.to_string_lossy().as_bytes());
    digest[..16].iter().map(|b| format!("{b:02x}")).collect()
}

impl KeyStore for OsKeyring {
    fn describe(&self) -> String {
        if cfg!(target_os = "windows") {
            "Windows Credential Manager".to_owned()
        } else if cfg!(target_os = "macos") {
            "macOS Keychain".to_owned()
        } else {
            "Secret Service".to_owned()
        }
    }

    fn read(&self) -> Result<Option<VaultKey>, KeyStoreError> {
        match self.entry.get_secret() {
            Ok(bytes) => {
                let bytes = Zeroizing::new(bytes);
                VaultKey::from_slice(&bytes)
                    .map(Some)
                    .map_err(|_| KeyStoreError("the keyring entry is not a vault key".to_owned()))
            }
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(KeyStoreError(e.to_string())),
        }
    }

    fn write(&self, key: &VaultKey) -> Result<(), KeyStoreError> {
        self.entry
            .set_secret(key.0.as_slice())
            .map_err(|e| KeyStoreError(e.to_string()))
    }
}

#[derive(Default)]
pub struct MemoryKeyStore {
    key: Mutex<Option<[u8; KEY_LEN]>>,
    unavailable: Option<String>,
}

impl MemoryKeyStore {
    pub fn unavailable(reason: &str) -> Self {
        Self {
            key: Mutex::new(None),
            unavailable: Some(reason.to_owned()),
        }
    }

    fn check(&self) -> Result<(), KeyStoreError> {
        self.unavailable
            .as_ref()
            .map_or(Ok(()), |reason| Err(KeyStoreError(reason.clone())))
    }
}

impl KeyStore for MemoryKeyStore {
    fn describe(&self) -> String {
        "memory".to_owned()
    }

    fn read(&self) -> Result<Option<VaultKey>, KeyStoreError> {
        self.check()?;
        let key = self.key.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(key.map(|bytes| VaultKey(Zeroizing::new(bytes))))
    }

    fn write(&self, key: &VaultKey) -> Result<(), KeyStoreError> {
        self.check()?;
        *self.key.lock().unwrap_or_else(PoisonError::into_inner) = Some(*key.0);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VaultStatus {
    Sealed { keyring: String, newly_sealed: bool },
    Plaintext { reason: String },
    Locked(Locked),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Locked {
    KeyMissing,
    KeyMismatch,
    KeyringUnavailable(String),
}

impl fmt::Display for Locked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::KeyMissing | Self::KeyMismatch => {
                f.write_str("Vault key does not match this data; import the recovery key.")
            }
            Self::KeyringUnavailable(reason) => write!(
                f,
                "The data is encrypted but the OS keyring can't be reached ({reason})."
            ),
        }
    }
}

impl fmt::Display for VaultStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sealed { keyring, .. } => {
                write!(f, "Secrets are encrypted; the key is in {keyring}.")
            }
            Self::Plaintext { reason } => write!(f, "Secrets are stored unencrypted: {reason}"),
            Self::Locked(locked) => write!(f, "{locked} Changes made here aren't saved."),
        }
    }
}

static VAULTS: LazyLock<Mutex<HashMap<String, Vault>>> = LazyLock::new(Mutex::default);

fn registry() -> std::sync::MutexGuard<'static, HashMap<String, Vault>> {
    VAULTS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn database_path(conn: &Connection) -> Option<String> {
    conn.path()
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
}

pub(crate) fn for_connection(conn: &Connection) -> Option<Vault> {
    database_path(conn).and_then(|path| registry().get(&path).cloned())
}

fn register(conn: &Connection, vault: Vault) {
    if let Some(path) = database_path(conn) {
        registry().insert(path, vault);
    }
}

fn unregister(conn: &Connection) {
    if let Some(path) = database_path(conn) {
        registry().remove(&path);
    }
}

pub(crate) struct Sealer(Option<Vault>);

impl Sealer {
    pub(crate) fn for_connection(conn: &Connection) -> Self {
        Self(for_connection(conn))
    }

    pub(crate) fn request_json(&self, request: &SavedRequest) -> Result<String, DbError> {
        if self.0.is_none() {
            return Ok(serde_json::to_string(request)?);
        }
        let mut request = request.clone();
        self.seal_all(request_credentials(&mut request))?;
        Ok(serde_json::to_string(&request)?)
    }

    pub(crate) fn auth_json(&self, auth: &AuthSettings) -> Result<String, DbError> {
        let mut auth = auth.clone();
        self.seal_all(auth_credentials(&mut auth))?;
        Ok(serde_json::to_string(&auth)?)
    }

    pub(crate) fn variables_json(&self, variables: &[Variable]) -> Result<String, DbError> {
        let mut variables = variables.to_vec();
        self.seal_all(variable_credentials(&mut variables))?;
        Ok(serde_json::to_string(&variables)?)
    }

    pub(crate) fn open_request(&self, request: &mut SavedRequest) {
        self.unseal_all(request_credentials(request));
    }

    pub(crate) fn open_auth(&self, auth: &mut AuthSettings) {
        self.unseal_all(auth_credentials(auth));
    }

    pub(crate) fn open_variables(&self, variables: &mut [Variable]) {
        self.unseal_all(variable_credentials(variables));
    }

    pub(crate) fn seal_all<'a>(
        &self,
        values: impl Iterator<Item = &'a mut String>,
    ) -> Result<(), VaultError> {
        let Some(vault) = &self.0 else {
            return Ok(());
        };
        for value in values {
            if rustman_core::secrets::is_secret_value(value) && !is_sealed(value) {
                *value = vault.seal(value)?;
            }
        }
        Ok(())
    }

    pub(crate) fn unseal_all<'a>(&self, values: impl Iterator<Item = &'a mut String>) {
        for value in values {
            if !is_sealed(value) {
                continue;
            }
            match self.0.as_ref().map(|vault| vault.unseal(value)) {
                Some(Ok(plain)) => *value = plain,
                Some(Err(e)) => {
                    eprintln!("rustman: a stored secret can't be opened: {e}");
                    value.clear();
                }
                None => value.clear(),
            }
        }
    }
}

pub fn seal_values<'a>(
    conn: &Connection,
    values: impl Iterator<Item = &'a mut String>,
) -> Result<(), String> {
    Sealer::for_connection(conn)
        .seal_all(values)
        .map_err(|e| e.to_string())
}

pub fn unseal_values<'a>(conn: &Connection, values: impl Iterator<Item = &'a mut String>) {
    Sealer::for_connection(conn).unseal_all(values);
}

fn meta(conn: &Connection, key: &str) -> Result<Option<String>, DbError> {
    let has_table: bool = conn.query_row(
        "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'vault_meta'",
        [],
        |r| r.get(0),
    )?;
    if !has_table {
        return Ok(None);
    }
    Ok(conn
        .query_row(
            "SELECT value FROM vault_meta WHERE key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()?)
}

fn key_opens(conn: &Connection, key: &VaultKey) -> Result<Option<bool>, DbError> {
    Ok(meta(conn, "key_check")?.map(|check| {
        Vault::new(key)
            .unseal(&check)
            .is_ok_and(|plain| plain == CHECK_TEXT)
    }))
}

pub fn unlock(
    conn: &Connection,
    data_dir: &Path,
    keys: &dyn KeyStore,
    writable: bool,
) -> Result<VaultStatus, String> {
    unlock_data(conn, data_dir, keys, writable).map_err(|e| e.to_string())
}

fn unlock_data(
    conn: &Connection,
    data_dir: &Path,
    keys: &dyn KeyStore,
    writable: bool,
) -> Result<VaultStatus, DbError> {
    unregister(conn);
    let sealed_before = meta(conn, "key_check")?.is_some();
    let stored = match keys.read() {
        Ok(stored) => stored,
        Err(e) if sealed_before => return Ok(VaultStatus::Locked(Locked::KeyringUnavailable(e.0))),
        Err(e) => {
            return Ok(VaultStatus::Plaintext {
                reason: format!("no OS keyring is available ({e})."),
            });
        }
    };
    if sealed_before {
        let Some(key) = stored else {
            return Ok(VaultStatus::Locked(Locked::KeyMissing));
        };
        if key_opens(conn, &key)? != Some(true) {
            return Ok(VaultStatus::Locked(Locked::KeyMismatch));
        }
        register(conn, Vault::new(&key));
        if writable {
            remove_backup(data_dir);
        }
        return Ok(VaultStatus::Sealed {
            keyring: keys.describe(),
            newly_sealed: false,
        });
    }
    if !writable {
        return Ok(VaultStatus::Plaintext {
            reason: "this window can't write the data, so it was not encrypted.".to_owned(),
        });
    }
    let key = match stored {
        Some(key) => key,
        None => match store_new_key(keys) {
            Ok(key) => key,
            Err(e) => {
                return Ok(VaultStatus::Plaintext {
                    reason: format!("the OS keyring refused the key ({e})."),
                });
            }
        },
    };
    back_up(conn, data_dir)?;
    seal_database(conn, &key)?;
    Ok(VaultStatus::Sealed {
        keyring: keys.describe(),
        newly_sealed: true,
    })
}

fn store_new_key(keys: &dyn KeyStore) -> Result<VaultKey, KeyStoreError> {
    let key = VaultKey::generate();
    keys.write(&key)?;
    match keys.read()? {
        Some(read) if read.same_as(&key) => Ok(key),
        _ => Err(KeyStoreError(
            "the stored key could not be read back".to_owned(),
        )),
    }
}

fn back_up(conn: &Connection, data_dir: &Path) -> Result<(), DbError> {
    let backup = data_dir.join(BACKUP_FILE);
    if backup.exists() {
        std::fs::remove_file(&backup)
            .map_err(|e| crate::data_dir::fs_error("replace", &backup, &e))?;
    }
    conn.execute("VACUUM INTO ?1", params![backup.to_string_lossy()])?;
    crate::data_dir::restrict(&backup, 0o600)
        .map_err(|e| crate::data_dir::fs_error("protect", &backup, &e))?;
    Ok(())
}

fn remove_backup(data_dir: &Path) {
    let backup = data_dir.join(BACKUP_FILE);
    if backup.exists()
        && let Err(e) = std::fs::remove_file(&backup)
    {
        eprintln!("rustman: cannot remove {}: {e}", backup.display());
    }
}

fn seal_database(conn: &Connection, key: &VaultKey) -> Result<(), DbError> {
    let vault = Vault::new(key);
    register(conn, vault.clone());
    let sealed = atomically(conn, || {
        for collection in collections::all(conn)? {
            collections::upsert(conn, &collection)?;
        }
        for group in groups::all(conn)? {
            groups::set_auth(conn, &group.id, &group.auth)?;
        }
        for request in requests::all(conn)? {
            requests::upsert(conn, &request)?;
        }
        for environment in environments::all(conn)? {
            environments::save(conn, &environment)?;
        }
        globals::save(conn, &globals::load(conn)?)?;
        proxy_rules::replace(conn, &proxy_rules::all(conn)?)?;
        conn.execute(
            "INSERT OR REPLACE INTO vault_meta (key, value) VALUES ('key_check', ?1), ('sealed_at', ?2)",
            params![
                vault.seal(CHECK_TEXT)?,
                rustman_core::time::now_millis().to_string()
            ],
        )?;
        Ok(())
    });
    if sealed.is_err() {
        unregister(conn);
        return sealed;
    }
    conn.execute_batch(
        "PRAGMA wal_checkpoint(TRUNCATE); VACUUM; PRAGMA wal_checkpoint(TRUNCATE);",
    )?;
    Ok(())
}

pub fn import_recovery_key(
    conn: &Connection,
    keys: &dyn KeyStore,
    recovery: &str,
) -> Result<(), String> {
    let key = VaultKey::from_recovery_text(recovery).map_err(|e| e.to_string())?;
    if key_opens(conn, &key).map_err(|e| e.to_string())? == Some(false) {
        return Err("This recovery key does not open this data.".to_owned());
    }
    keys.write(&key).map_err(|e| e.to_string())
}

pub fn export_recovery_key(keys: &dyn KeyStore) -> Result<Option<Zeroizing<String>>, String> {
    Ok(keys
        .read()
        .map_err(|e| e.to_string())?
        .map(|key| key.to_recovery_text()))
}

pub fn sealed_count(conn: &Connection) -> Result<u64, String> {
    let count = |sql: &str| -> rusqlite::Result<i64> {
        conn.query_row(sql, params![SEALED_PREFIX], |r| r.get(0))
    };
    let occurrences = |table: &str, column: &str| {
        format!(
            "SELECT COALESCE(SUM((length({column}) - length(replace({column}, ?1, ''))) / length(?1)), 0) FROM {table}"
        )
    };
    let total: i64 = [
        ("requests", "data"),
        ("collections", "variables_json"),
        ("collections", "auth_json"),
        ("groups", "auth_json"),
        ("environments", "variables"),
        ("globals", "variables_json"),
        ("proxy_rules", "rule_json"),
        ("session", "data"),
    ]
    .iter()
    .map(|(table, column)| count(&occurrences(table, column)))
    .sum::<rusqlite::Result<i64>>()
    .map_err(|e| e.to_string())?;
    Ok(u64::try_from(total).unwrap_or(0))
}

pub fn is_vault_sealed(conn: &Connection) -> Result<bool, String> {
    meta(conn, "key_check")
        .map(|check| check.is_some())
        .map_err(|e| e.to_string())
}

pub(crate) fn vault_meta_table(tx: &rusqlite::Transaction<'_>) -> rusqlite::Result<()> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS vault_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL)",
    )
}
