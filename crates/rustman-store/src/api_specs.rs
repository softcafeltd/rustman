use rusqlite::{Connection, params};
use rustman_core::domain::api_spec::{ApiSpec, SpecFormat};

use crate::error::{DbError, atomically};

pub(crate) fn all(conn: &Connection) -> Result<Vec<ApiSpec>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT id, collection_id, name, format, source, imported_at \
         FROM api_specs ORDER BY imported_at ASC, id ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        let format: String = r.get(3)?;
        Ok((
            ApiSpec {
                id: r.get(0)?,
                collection_id: r.get(1)?,
                name: r.get(2)?,
                format: SpecFormat::OpenApi3,
                source: r.get(4)?,
                imported_at: r.get(5)?,
            },
            format,
        ))
    })?;
    let mut specs = Vec::new();
    for row in rows {
        let (mut spec, format) = row?;
        match SpecFormat::parse(&format) {
            Some(format) => {
                spec.format = format;
                specs.push(spec);
            }
            None => eprintln!(
                "rustman: API spec {} has an unknown format {format:?}",
                spec.id
            ),
        }
    }
    Ok(specs)
}

/// Stores `spec` as the only one of its collection: a collection has one
/// spec at a time, so a new one replaces the old.
pub(crate) fn put(conn: &Connection, spec: &ApiSpec) -> Result<(), DbError> {
    atomically(conn, || {
        conn.execute(
            "DELETE FROM api_specs WHERE collection_id = ?1 AND id != ?2",
            params![spec.collection_id, spec.id],
        )?;
        conn.execute(
            "INSERT INTO api_specs (id, collection_id, name, format, source, imported_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
             ON CONFLICT(id) DO UPDATE SET collection_id = excluded.collection_id, \
             name = excluded.name, format = excluded.format, source = excluded.source, \
             imported_at = excluded.imported_at",
            params![
                spec.id,
                spec.collection_id,
                spec.name,
                spec.format.as_str(),
                spec.source,
                spec.imported_at
            ],
        )?;
        Ok(())
    })
}

pub(crate) fn delete(conn: &Connection, id: &str) -> Result<(), DbError> {
    conn.execute("DELETE FROM api_specs WHERE id = ?1", params![id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use rustman_core::domain::collection::Collection;

    use super::*;

    fn collection(conn: &Connection, id: &str) {
        crate::collections::insert(
            conn,
            &Collection {
                baseline_rules: Default::default(),
                id: id.into(),
                name: id.into(),
                created_at: 0,
                variables: Vec::new(),
                auth: Default::default(),
                passthrough: Default::default(),
            },
        )
        .unwrap();
    }

    #[test]
    fn a_new_spec_replaces_the_collections_old_one() {
        let conn = crate::schema::open_in_memory().unwrap();
        collection(&conn, "c1");
        let first = ApiSpec::new("c1", "a.yaml", SpecFormat::OpenApi3, "openapi: 3.0.0", 1);
        let second = ApiSpec::new("c1", "b.json", SpecFormat::Swagger2, "{}", 2);
        put(&conn, &first).unwrap();
        put(&conn, &second).unwrap();
        assert_eq!(all(&conn).unwrap(), std::slice::from_ref(&second));
        put(&conn, &second).unwrap();
        assert_eq!(all(&conn).unwrap().len(), 1);
        delete(&conn, &second.id).unwrap();
        assert!(all(&conn).unwrap().is_empty());
    }

    #[test]
    fn deleting_the_collection_deletes_its_spec() {
        let conn = crate::schema::open_in_memory().unwrap();
        collection(&conn, "c1");
        put(
            &conn,
            &ApiSpec::new("c1", "a", SpecFormat::OpenApi3, "x", 1),
        )
        .unwrap();
        crate::collections::delete(&conn, "c1").unwrap();
        assert!(all(&conn).unwrap().is_empty());
    }

    #[test]
    fn a_spec_needs_an_existing_collection() {
        let conn = crate::schema::open_in_memory().unwrap();
        assert!(
            put(
                &conn,
                &ApiSpec::new("nope", "a", SpecFormat::OpenApi3, "x", 1)
            )
            .is_err()
        );
    }
}
