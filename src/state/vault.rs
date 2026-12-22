use std::fmt;
use std::sync::Arc;

use rustman_store::vault::{KeyStore, VaultStatus, Zeroizing};

#[derive(Clone)]
pub struct RecoveryText(pub Arc<Zeroizing<String>>);

impl fmt::Debug for RecoveryText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RecoveryText(..)")
    }
}

pub struct VaultPanel {
    pub keys: Arc<dyn KeyStore>,
    pub status: Option<VaultStatus>,
    pub warning: Option<String>,
    pub require: bool,
    pub sealed: Option<u64>,
    pub recovery_shown: Option<RecoveryText>,
    pub import_text: Zeroizing<String>,
    pub importing: bool,
    pub outcome: Option<Result<String, String>>,
}

impl VaultPanel {
    pub fn new(
        keys: Arc<dyn KeyStore>,
        status: Option<VaultStatus>,
        require: bool,
        sealed: Option<u64>,
    ) -> Self {
        let warning = match &status {
            Some(status @ (VaultStatus::Plaintext { .. } | VaultStatus::Locked(_))) => {
                Some(status.to_string())
            }
            _ => None,
        };
        Self {
            keys,
            status,
            warning,
            require,
            sealed,
            recovery_shown: None,
            import_text: Zeroizing::new(String::new()),
            importing: false,
            outcome: None,
        }
    }
}
