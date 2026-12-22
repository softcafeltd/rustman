use rusqlite::{Connection, params};
use rustman_core::mock::{Mock, MockOptions};

use crate::error::DbError;

pub(crate) fn all(conn: &Connection) -> Result<Vec<Mock>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT id, collection_id, port, options_json, auto_start FROM mocks ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        let id: String = r.get(0)?;
        let options: String = r.get(3)?;
        let options = serde_json::from_str(&options).unwrap_or_else(|error| {
            eprintln!("rustman: the options of mock {id} can't be read: {error}");
            MockOptions::default()
        });
        Ok(Mock {
            id,
            collection_id: r.get(1)?,
            port: r.get(2)?,
            options,
            auto_start: r.get(4)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Stores `mock` as the only one of its collection.
pub(crate) fn put(conn: &Connection, mock: &Mock) -> Result<(), DbError> {
    let options = serde_json::to_string(&mock.options)?;
    conn.execute(
        "INSERT INTO mocks (id, collection_id, port, options_json, auto_start) \
         VALUES (?1, ?2, ?3, ?4, ?5) \
         ON CONFLICT(collection_id) DO UPDATE SET id = excluded.id, port = excluded.port, \
         options_json = excluded.options_json, auto_start = excluded.auto_start",
        params![
            mock.id,
            mock.collection_id,
            mock.port,
            options,
            mock.auto_start
        ],
    )?;
    Ok(())
}

pub(crate) fn delete(conn: &Connection, id: &str) -> Result<(), DbError> {
    conn.execute("DELETE FROM mocks WHERE id = ?1", params![id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use rustman_core::domain::collection::Collection;
    use rustman_core::mock::Latency;

    use super::*;

    #[test]
    fn a_collection_keeps_one_mock_and_takes_it_along_when_deleted() {
        let conn = crate::schema::open_in_memory().unwrap();
        let collection = Collection::new("c".into());
        crate::collections::insert(&conn, &collection).unwrap();
        put(&conn, &Mock::new(collection.id.clone())).unwrap();
        let mock = Mock {
            port: Some(4010),
            options: MockOptions {
                base_path: "/v1".into(),
                latency: Latency {
                    min_ms: 5,
                    max_ms: 50,
                },
                ..MockOptions::default()
            },
            auto_start: true,
            ..Mock::new(collection.id.clone())
        };
        put(&conn, &mock).unwrap();
        assert_eq!(all(&conn).unwrap(), std::slice::from_ref(&mock));

        conn.execute("DELETE FROM collections WHERE id = ?1", [&collection.id])
            .unwrap();
        assert!(all(&conn).unwrap().is_empty());
        delete(&conn, &mock.id).unwrap();
    }
}
