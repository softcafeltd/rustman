use rusqlite::{Connection, OptionalExtension, params};
use rustman_core::past_run::{KEPT_PER_COLLECTION, RunHeader, RunSummary, StoredItem, StoredRun};

use crate::error::{DbError, atomically};

/// A collection's runs, newest first. A run whose summary can't be read is
/// left out of the list.
pub(crate) fn list(conn: &Connection, collection_id: &str) -> Result<Vec<RunHeader>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT id, collection_id, env_id, started_at, finished_at, summary_json \
         FROM runs WHERE collection_id = ?1 ORDER BY started_at DESC, rowid DESC",
    )?;
    let rows = stmt.query_map([collection_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, String>(5)?,
        ))
    })?;
    let mut headers = Vec::new();
    for row in rows {
        let (id, collection_id, env_id, started_at, finished_at, summary_json) = row?;
        match serde_json::from_str::<RunSummary>(&summary_json) {
            Ok(summary) => headers.push(RunHeader {
                id,
                collection_id,
                env_id,
                started_at,
                finished_at,
                summary,
            }),
            Err(error) => eprintln!("rustman: the run {id} could not be read: {error}"),
        }
    }
    Ok(headers)
}

/// The run with `id`, or `None` when there is none. A run with an item that
/// can't be read is an error, not a shorter run: a rerun of its failures
/// must not silently miss one.
pub(crate) fn get(conn: &Connection, id: &str) -> Result<Option<StoredRun>, DbError> {
    let header = conn
        .query_row(
            "SELECT collection_id, env_id, started_at, finished_at, summary_json \
             FROM runs WHERE id = ?1",
            [id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, String>(4)?,
                ))
            },
        )
        .optional()?;
    let Some((collection_id, env_id, started_at, finished_at, summary_json)) = header else {
        return Ok(None);
    };
    let mut stmt = conn.prepare(
        "SELECT request_id, iteration, outcome_json FROM run_items WHERE run_id = ?1 ORDER BY seq ASC",
    )?;
    let rows = stmt.query_map([id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<i64>>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    let mut items = Vec::new();
    for row in rows {
        let (request_id, iteration, outcome_json) = row?;
        items.push(StoredItem {
            request_id,
            iteration: iteration.and_then(|i| usize::try_from(i).ok()),
            outcome: serde_json::from_str(&outcome_json)?,
        });
    }
    Ok(Some(StoredRun {
        header: RunHeader {
            id: id.to_owned(),
            collection_id,
            env_id,
            started_at,
            finished_at,
            summary: serde_json::from_str(&summary_json)?,
        },
        items,
    }))
}

/// Keeps `run`, then drops its collection's runs beyond the newest
/// [`KEPT_PER_COLLECTION`], in one write.
pub(crate) fn put(conn: &Connection, run: &StoredRun) -> Result<(), DbError> {
    let header = &run.header;
    atomically(conn, || {
        conn.execute(
            "INSERT INTO runs (id, collection_id, env_id, started_at, finished_at, summary_json) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                header.id,
                header.collection_id,
                header.env_id,
                header.started_at,
                header.finished_at,
                serde_json::to_string(&header.summary)?
            ],
        )?;
        let mut insert = conn.prepare(
            "INSERT INTO run_items (run_id, seq, request_id, iteration, outcome_json) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for (seq, item) in run.items.iter().enumerate() {
            insert.execute(params![
                header.id,
                i64::try_from(seq).unwrap_or(i64::MAX),
                item.request_id,
                item.iteration.and_then(|i| i64::try_from(i).ok()),
                serde_json::to_string(&item.outcome)?
            ])?;
        }
        conn.execute(
            "DELETE FROM runs WHERE collection_id = ?1 AND id NOT IN ( \
                 SELECT id FROM runs WHERE collection_id = ?1 \
                 ORDER BY started_at DESC, rowid DESC LIMIT ?2)",
            params![
                header.collection_id,
                i64::try_from(KEPT_PER_COLLECTION).unwrap_or(i64::MAX)
            ],
        )?;
        Ok(())
    })
}

pub(crate) fn delete(conn: &Connection, id: &str) -> Result<(), DbError> {
    conn.execute("DELETE FROM runs WHERE id = ?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use rustman_core::batch::Outcome;
    use rustman_core::domain::collection::Collection;

    use super::*;

    fn seeded() -> (Connection, String) {
        let conn = crate::schema::open_in_memory().unwrap();
        let collection = Collection::new("c".to_owned());
        crate::collections::insert(&conn, &collection).unwrap();
        (conn, collection.id)
    }

    fn outcome(name: &str, passed: bool) -> Outcome {
        Outcome {
            name: name.to_owned(),
            method: "GET",
            url: "http://api.test/x".to_owned(),
            status: if passed { 200 } else { 503 },
            duration_ms: 4,
            size: 0,
            error: None,
            tests: Vec::new(),
            unresolved: Vec::new(),
            iteration: None,
            skipped: false,
            attempts: 2,
            passed,
        }
    }

    fn run_at(collection_id: &str, started_at: i64, names: &[(&str, bool)]) -> StoredRun {
        let mut run = StoredRun::new(
            collection_id.to_owned(),
            "env".to_owned(),
            started_at,
            names
                .iter()
                .enumerate()
                .map(|(i, (name, passed))| StoredItem {
                    request_id: format!("req-{name}"),
                    iteration: (i % 2 == 1).then_some(i),
                    outcome: outcome(name, *passed),
                })
                .collect(),
            RunSummary::default(),
        );
        run.header.started_at = started_at;
        run
    }

    #[test]
    fn a_run_is_read_back_whole() {
        let (conn, collection_id) = seeded();
        let mut run = run_at(&collection_id, 10, &[("a", true), ("b", false)]);
        run.header.summary.note = Some("Stopped by script".to_owned());

        put(&conn, &run).unwrap();

        assert_eq!(get(&conn, &run.header.id).unwrap(), Some(run.clone()));
        assert_eq!(list(&conn, &collection_id).unwrap(), [run.header]);
    }

    #[test]
    fn a_run_survives_closing_and_reopening_the_database() {
        let dir = std::env::temp_dir().join(format!("rustman-runs-reopen-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let run = {
            let conn = crate::schema::open(&dir).unwrap();
            let collection = Collection::new("c".to_owned());
            crate::collections::insert(&conn, &collection).unwrap();
            let run = run_at(&collection.id, 7, &[("a", false)]);
            put(&conn, &run).unwrap();
            run
        };

        let reopened = crate::schema::open(&dir).unwrap();

        assert_eq!(get(&reopened, &run.header.id).unwrap(), Some(run.clone()));
        assert_eq!(
            list(&reopened, &run.header.collection_id).unwrap(),
            [run.header]
        );
        drop(reopened);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_unknown_run_is_none() {
        let (conn, _) = seeded();
        assert_eq!(get(&conn, "missing").unwrap(), None);
    }

    #[test]
    fn runs_list_newest_first_and_per_collection() {
        let (conn, collection_id) = seeded();
        let other = Collection::new("other".to_owned());
        crate::collections::insert(&conn, &other).unwrap();
        put(&conn, &run_at(&collection_id, 1, &[("old", true)])).unwrap();
        put(&conn, &run_at(&collection_id, 3, &[("new", true)])).unwrap();
        put(&conn, &run_at(&other.id, 2, &[("elsewhere", true)])).unwrap();

        let started: Vec<i64> = list(&conn, &collection_id)
            .unwrap()
            .iter()
            .map(|h| h.started_at)
            .collect();

        assert_eq!(started, [3, 1]);
    }

    #[test]
    fn only_the_newest_fifty_runs_of_a_collection_are_kept() {
        let (conn, collection_id) = seeded();
        let other = Collection::new("other".to_owned());
        crate::collections::insert(&conn, &other).unwrap();
        put(&conn, &run_at(&other.id, 0, &[("keep", true)])).unwrap();
        let oldest = run_at(&collection_id, 1, &[("a", true)]);
        put(&conn, &oldest).unwrap();
        for at in 2..=51 {
            put(&conn, &run_at(&collection_id, at, &[("a", true)])).unwrap();
        }

        let kept = list(&conn, &collection_id).unwrap();

        assert_eq!(kept.len(), KEPT_PER_COLLECTION);
        assert!(kept.iter().all(|h| h.id != oldest.header.id));
        assert_eq!(get(&conn, &oldest.header.id).unwrap(), None);
        let orphans: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM run_items WHERE run_id = ?1",
                [&oldest.header.id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(orphans, 0, "a dropped run takes its items with it");
        assert_eq!(list(&conn, &other.id).unwrap().len(), 1);
    }

    #[test]
    fn deleting_a_collection_deletes_its_runs() {
        let (conn, collection_id) = seeded();
        put(&conn, &run_at(&collection_id, 1, &[("a", true)])).unwrap();

        crate::collections::delete(&conn, &collection_id).unwrap();

        assert!(list(&conn, &collection_id).unwrap().is_empty());
        let items: i64 = conn
            .query_row("SELECT COUNT(*) FROM run_items", [], |r| r.get(0))
            .unwrap();
        assert_eq!(items, 0);
    }

    #[test]
    fn deleting_a_request_keeps_the_record_of_its_run() {
        let (conn, collection_id) = seeded();
        let run = run_at(&collection_id, 1, &[("a", false)]);
        put(&conn, &run).unwrap();

        crate::requests::delete(&conn, "req-a").unwrap();

        assert_eq!(get(&conn, &run.header.id).unwrap().unwrap().items.len(), 1);
    }

    #[test]
    fn a_run_with_an_unreadable_item_is_an_error() {
        let (conn, collection_id) = seeded();
        let run = run_at(&collection_id, 1, &[("a", false)]);
        put(&conn, &run).unwrap();
        conn.execute("UPDATE run_items SET outcome_json = '{'", [])
            .unwrap();

        assert!(get(&conn, &run.header.id).is_err());
    }

    #[test]
    fn a_run_that_fails_halfway_leaves_nothing() {
        let (conn, collection_id) = seeded();
        let run = run_at(&collection_id, 1, &[("a", true), ("b", true)]);
        put(&conn, &run).unwrap();

        assert!(put(&conn, &run).is_err(), "the id is taken");

        assert_eq!(list(&conn, &collection_id).unwrap().len(), 1);
    }
}
