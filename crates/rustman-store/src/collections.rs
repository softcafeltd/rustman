use rusqlite::{Connection, params};
use rustman_core::baseline::BaselineRules;
use rustman_core::domain::collection::Collection;
use rustman_core::domain::model::AuthSettings;
use rustman_core::domain::passthrough::Passthrough;
use rustman_core::domain::variable::Variable;

use crate::error::{DbError, atomically};
use crate::groups;
use crate::vault::Sealer;

pub(crate) fn all(conn: &Connection) -> Result<Vec<Collection>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT id, name, created_at, variables_json, passthrough_json, auth_json, baseline_rules_json \
         FROM collections ORDER BY created_at ASC",
    )?;
    let sealer = Sealer::for_connection(conn);
    let rows = stmt.query_map([], |r| {
        let variables_json: String = r.get(3)?;
        let passthrough_json: String = r.get(4)?;
        let auth_json: String = r.get(5)?;
        let baseline_rules_json: String = r.get(6)?;
        let mut variables: Vec<Variable> =
            serde_json::from_str(&variables_json).unwrap_or_default();
        let mut auth: AuthSettings = serde_json::from_str(&auth_json).unwrap_or_default();
        sealer.open_variables(&mut variables);
        sealer.open_auth(&mut auth);
        Ok(Collection {
            id: r.get(0)?,
            name: r.get(1)?,
            created_at: r.get(2)?,
            variables,
            auth,
            passthrough: serde_json::from_str(&passthrough_json).unwrap_or_default(),
            baseline_rules: serde_json::from_str(&baseline_rules_json).unwrap_or_default(),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn baseline_rules_json(rules: &BaselineRules) -> Result<String, DbError> {
    Ok(serde_json::to_string(rules)?)
}

fn passthrough_json(passthrough: &Passthrough) -> Result<String, DbError> {
    Ok(serde_json::to_string(passthrough)?)
}

pub(crate) fn insert(conn: &Connection, c: &Collection) -> Result<(), DbError> {
    let sealer = Sealer::for_connection(conn);
    conn.execute(
        "INSERT INTO collections (id, name, created_at, variables_json, passthrough_json, auth_json, baseline_rules_json) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            c.id,
            c.name,
            c.created_at,
            sealer.variables_json(&c.variables)?,
            passthrough_json(&c.passthrough)?,
            sealer.auth_json(&c.auth)?,
            baseline_rules_json(&c.baseline_rules)?
        ],
    )?;
    Ok(())
}

/// Inserts `c`, or renames the collection with its id and replaces its
/// variables and auth.
pub(crate) fn upsert(conn: &Connection, c: &Collection) -> Result<(), DbError> {
    let sealer = Sealer::for_connection(conn);
    conn.execute(
        "INSERT INTO collections (id, name, created_at, variables_json, passthrough_json, auth_json, baseline_rules_json) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
         ON CONFLICT(id) DO UPDATE SET name = excluded.name, \
         variables_json = excluded.variables_json, passthrough_json = excluded.passthrough_json, \
         auth_json = excluded.auth_json, baseline_rules_json = excluded.baseline_rules_json",
        params![
            c.id,
            c.name,
            c.created_at,
            sealer.variables_json(&c.variables)?,
            passthrough_json(&c.passthrough)?,
            sealer.auth_json(&c.auth)?,
            baseline_rules_json(&c.baseline_rules)?
        ],
    )?;
    Ok(())
}

pub(crate) fn rename(conn: &Connection, id: &str, name: &str) -> Result<(), DbError> {
    conn.execute(
        "UPDATE collections SET name=?1 WHERE id=?2",
        params![name, id],
    )?;
    Ok(())
}

/// Deletes the collection with every request and group inside it.
pub(crate) fn delete(conn: &Connection, id: &str) -> Result<(), DbError> {
    atomically(conn, || {
        conn.execute("DELETE FROM requests WHERE collection_id=?1", params![id])?;
        let groups = groups::all(conn)?;
        let mut delete_group = conn.prepare_cached("DELETE FROM groups WHERE id=?1")?;
        for group in groups::descendants(&groups, id, true) {
            delete_group.execute(params![group])?;
        }
        conn.execute("DELETE FROM collections WHERE id=?1", params![id])?;
        Ok(())
    })
}
