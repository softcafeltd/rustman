//! The capture proxy's certificate authority. Its private key is only ever
//! stored sealed: a system may trust what it signs.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};
use rustman_core::capture::ProxyCa;

use crate::error::DbError;
use crate::vault;

const NEEDS_VAULT: &str =
    "HTTPS capture needs encrypted storage, so its private key is never on disk as it is";

/// Tells the authorities of several data directories apart.
pub fn proxy_ca_name(data_dir: &Path) -> String {
    let id = vault::account_for(data_dir);
    format!("Rustman Local Proxy CA {}", id.get(..8).unwrap_or(&id))
}

pub fn load_proxy_ca(conn: &Connection) -> Result<Option<ProxyCa>, String> {
    let Some(mut ca) = read(conn).map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let vault = vault::for_connection(conn).ok_or(NEEDS_VAULT)?;
    ca.key_pem = vault.unseal(&ca.key_pem).map_err(|e| e.to_string())?;
    Ok(Some(ca))
}

/// Keeps `ca` instead of any earlier one.
pub fn save_proxy_ca(conn: &Connection, ca: &ProxyCa) -> Result<(), String> {
    let vault = vault::for_connection(conn).ok_or(NEEDS_VAULT)?;
    let key = vault.seal(&ca.key_pem).map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT OR REPLACE INTO proxy_ca (id, name, cert_pem, key_sealed, created_at) \
         VALUES (1, ?1, ?2, ?3, ?4)",
        params![ca.name, ca.cert_pem, key, ca.created_at],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn read(conn: &Connection) -> Result<Option<ProxyCa>, DbError> {
    Ok(conn
        .query_row(
            "SELECT name, cert_pem, key_sealed, created_at FROM proxy_ca WHERE id = 1",
            [],
            |r| {
                Ok(ProxyCa {
                    name: r.get(0)?,
                    cert_pem: r.get(1)?,
                    key_pem: r.get(2)?,
                    created_at: r.get(3)?,
                })
            },
        )
        .optional()?)
}
