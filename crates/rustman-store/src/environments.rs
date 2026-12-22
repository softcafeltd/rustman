use std::collections::{BTreeSet, HashMap};

use rusqlite::{Connection, params};
use rustman_core::domain::environment::AppEnvironment;
use serde::{Deserialize, Serialize};

use crate::error::{DbError, atomically};
use crate::vault::Sealer;

/// The `variable_flags` column: names only, the values live in `variables`.
#[derive(Default, Serialize, Deserialize)]
struct Flags {
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    disabled: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    secret: BTreeSet<String>,
}

pub(crate) fn all(conn: &Connection) -> Result<Vec<AppEnvironment>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT id, name, variables, is_active, variable_flags, protected, color, allowed_hosts
         FROM environments ORDER BY name ASC",
    )?;
    let sealer = Sealer::for_connection(conn);
    let rows = stmt.query_map([], |r| {
        let id: String = r.get(0)?;
        let mut variables = variables(r.get_ref(2)?.as_str()?, &id);
        sealer.unseal_all(variables.values_mut());
        let flags = flags(r.get_ref(4)?.as_str()?, &id);
        let disabled = flags
            .disabled
            .iter()
            .filter_map(|name| variables.remove_entry(name))
            .collect();
        Ok(AppEnvironment {
            variables,
            disabled,
            secret: flags.secret,
            id,
            name: r.get(1)?,
            is_active: r.get(3)?,
            protected: r.get(5)?,
            color: r.get(6)?,
            allowed_hosts: r.get(7)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Unreadable flags load as none: every variable enabled, none secret.
fn flags(json: &str, env_id: &str) -> Flags {
    serde_json::from_str(json).unwrap_or_else(|e| {
        eprintln!("rustman: environment {env_id} has unreadable variable flags: {e}");
        Flags::default()
    })
}

/// An environment whose variables don't decode still loads, empty, so it
/// can be fixed from the UI rather than vanishing.
fn variables(json: &str, env_id: &str) -> HashMap<String, String> {
    serde_json::from_str(json).unwrap_or_else(|e| {
        eprintln!("rustman: environment {env_id} has unreadable variables: {e}");
        HashMap::new()
    })
}

/// Saves `env`, deactivating every other environment when it is active.
///
/// Variables that didn't decode load as an empty map; saving that empty map
/// back keeps the stored text, so a rename or an activation can't destroy
/// what is still there to be repaired.
pub(crate) fn save(conn: &Connection, env: &AppEnvironment) -> Result<(), DbError> {
    let sealer = Sealer::for_connection(conn);
    let mut all: HashMap<&String, String> = env
        .all_values()
        .map(|(name, value)| (name, value.clone()))
        .collect();
    sealer.seal_all(
        all.iter_mut()
            .filter(|(name, _)| env.secret.contains(name.as_str()))
            .map(|(_, value)| value),
    )?;
    let variables = serde_json::to_string(&all)?;
    let flags = serde_json::to_string(&Flags {
        disabled: env
            .disabled
            .keys()
            .filter(|name| !env.variables.contains_key(*name))
            .cloned()
            .collect(),
        secret: env.secret.clone(),
    })?;
    atomically(conn, || {
        if env.is_active {
            conn.execute("UPDATE environments SET is_active=0", [])?;
        }
        conn.execute(
            "INSERT INTO environments (id, name, variables, is_active, variable_flags, protected, color,
                                       allowed_hosts)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
                 name = excluded.name,
                 is_active = excluded.is_active,
                 variable_flags = excluded.variable_flags,
                 protected = excluded.protected,
                 color = excluded.color,
                 allowed_hosts = excluded.allowed_hosts,
                 variables = CASE
                     WHEN excluded.variables = '{}' AND NOT json_valid(environments.variables)
                     THEN environments.variables
                     ELSE excluded.variables
                 END",
            params![
                env.id,
                env.name,
                variables,
                env.is_active,
                flags,
                env.protected,
                env.color,
                env.allowed_hosts
            ],
        )?;
        Ok(())
    })
}

/// Makes `id` the only active environment; no id activates none.
pub(crate) fn set_active(conn: &Connection, id: Option<&str>) -> Result<(), DbError> {
    conn.execute(
        "UPDATE environments SET is_active = (id IS ?1)",
        params![id],
    )?;
    Ok(())
}

pub(crate) fn delete(conn: &Connection, id: &str) -> Result<(), DbError> {
    conn.execute("DELETE FROM environments WHERE id=?1", params![id])?;
    Ok(())
}
