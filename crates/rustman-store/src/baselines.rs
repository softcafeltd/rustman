use rusqlite::{Connection, params};
use rustman_core::baseline::{Snapshot, StoredBaseline};

use crate::error::{DbError, atomically};

pub(crate) fn all(conn: &Connection) -> Result<Vec<StoredBaseline>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT request_id, env_id, recorded_at, snapshot_json \
         FROM baselines ORDER BY request_id ASC, env_id ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, String>(3)?,
        ))
    })?;
    let mut baselines = Vec::new();
    for row in rows {
        let (request_id, env_id, recorded_at, json) = row?;
        match serde_json::from_str::<Snapshot>(&json) {
            Ok(snapshot) => baselines.push(StoredBaseline {
                env_id,
                recorded_at,
                snapshot,
            }),
            Err(error) => eprintln!(
                "rustman: the baseline of request {request_id} could not be read: {error}"
            ),
        }
    }
    Ok(baselines)
}

pub(crate) fn put(conn: &Connection, baselines: &[StoredBaseline]) -> Result<(), DbError> {
    atomically(conn, || {
        let mut stmt = conn.prepare(
            "INSERT INTO baselines (request_id, env_id, recorded_at, snapshot_json) \
             VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT(request_id, env_id) DO UPDATE SET \
             recorded_at = excluded.recorded_at, snapshot_json = excluded.snapshot_json",
        )?;
        for baseline in baselines {
            stmt.execute(params![
                baseline.snapshot.request_id,
                baseline.env_id,
                baseline.recorded_at,
                serde_json::to_string(&baseline.snapshot)?
            ])?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(request_id: &str, status: u16) -> Snapshot {
        Snapshot {
            request_id: request_id.to_owned(),
            status,
            content_type: "application/json".to_owned(),
            headers: Vec::new(),
            body: "{}".to_owned(),
        }
    }

    fn stored(request_id: &str, env_id: &str, status: u16, at: i64) -> StoredBaseline {
        StoredBaseline {
            env_id: env_id.to_owned(),
            recorded_at: at,
            snapshot: snapshot(request_id, status),
        }
    }

    fn add_request(conn: &Connection, id: &str) {
        let collection_id: String = conn
            .query_row("SELECT id FROM collections", [], |r| r.get(0))
            .unwrap();
        let mut request =
            rustman_core::domain::collection::SavedRequest::new_in(collection_id, "n".to_owned());
        request.id = id.to_owned();
        crate::requests::upsert(conn, &request).unwrap();
    }

    fn seeded() -> Connection {
        let conn = crate::schema::open_in_memory().unwrap();
        crate::collections::insert(
            &conn,
            &rustman_core::domain::collection::Collection::new("c".to_owned()),
        )
        .unwrap();
        conn
    }

    #[test]
    fn recording_again_replaces_the_baseline_of_that_request_and_environment() {
        let conn = seeded();
        add_request(&conn, "r1");
        add_request(&conn, "r2");

        put(
            &conn,
            &[
                stored("r1", "", 200, 1),
                stored("r1", "e1", 200, 1),
                stored("r2", "", 200, 1),
            ],
        )
        .unwrap();
        put(&conn, &[stored("r1", "", 500, 2)]).unwrap();

        let all = all(&conn).unwrap();
        assert_eq!(all.len(), 3);
        let first = all
            .iter()
            .find(|b| b.snapshot.request_id == "r1" && b.env_id.is_empty())
            .unwrap();
        assert_eq!((first.snapshot.status, first.recorded_at), (500, 2));
    }

    #[test]
    fn deleting_a_request_deletes_its_baselines() {
        let conn = seeded();
        add_request(&conn, "r1");
        put(&conn, &[stored("r1", "", 200, 1)]).unwrap();

        conn.execute("DELETE FROM requests WHERE id = 'r1'", [])
            .unwrap();

        assert!(all(&conn).unwrap().is_empty());
    }

    #[test]
    fn saving_a_request_again_keeps_its_baselines() {
        let conn = seeded();
        let collection_id: String = conn
            .query_row("SELECT id FROM collections", [], |r| r.get(0))
            .unwrap();
        let mut request =
            rustman_core::domain::collection::SavedRequest::new_in(collection_id, "n".to_owned());
        crate::requests::upsert(&conn, &request).unwrap();
        put(&conn, &[stored(&request.id, "", 200, 1)]).unwrap();

        request.url = "http://other.test".to_owned();
        crate::requests::upsert(&conn, &request).unwrap();

        assert_eq!(all(&conn).unwrap().len(), 1);
    }

    #[test]
    fn a_baseline_of_a_request_that_does_not_exist_is_refused() {
        let conn = seeded();

        assert!(put(&conn, &[stored("ghost", "", 200, 1)]).is_err());
    }
}
