use rusqlite::{Connection, OptionalExtension, params};
use rustman_core::load::{KEPT_LOAD_RUNS, LoadSummary, SecondStats, StoredLoadRun};

use crate::error::{DbError, atomically};

pub(crate) fn list(conn: &Connection, collection_id: &str) -> Result<Vec<StoredLoadRun>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT id, collection_id, started_at, plan_json, summary_json FROM load_runs \
         WHERE collection_id = ?1 ORDER BY started_at DESC, rowid DESC",
    )?;
    let rows = stmt.query_map([collection_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
        ))
    })?;
    let mut runs = Vec::new();
    for row in rows {
        let (id, collection_id, started_at, plan_json, summary_json) = row?;
        let parsed = serde_json::from_str(&plan_json)
            .and_then(|setup| Ok((setup, serde_json::from_str::<LoadSummary>(&summary_json)?)));
        match parsed {
            Ok((setup, summary)) => runs.push(StoredLoadRun {
                id,
                collection_id,
                started_at,
                setup,
                summary,
            }),
            Err(error) => eprintln!("rustman: the load run {id} could not be read: {error}"),
        }
    }
    Ok(runs)
}

pub(crate) fn get(conn: &Connection, id: &str) -> Result<Option<StoredLoadRun>, DbError> {
    let row = conn
        .query_row(
            "SELECT collection_id, started_at, plan_json, summary_json, series_json \
             FROM load_runs WHERE id = ?1",
            [id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            },
        )
        .optional()?;
    let Some((collection_id, started_at, plan_json, summary_json, series_json)) = row else {
        return Ok(None);
    };
    let mut summary: LoadSummary = serde_json::from_str(&summary_json)?;
    summary.series = serde_json::from_str::<Vec<SecondStats>>(&series_json)?;
    Ok(Some(StoredLoadRun {
        id: id.to_owned(),
        collection_id,
        started_at,
        setup: serde_json::from_str(&plan_json)?,
        summary,
    }))
}

pub(crate) fn put(conn: &Connection, run: &StoredLoadRun) -> Result<(), DbError> {
    let mut summary = run.summary.clone();
    let series = std::mem::take(&mut summary.series);
    atomically(conn, || {
        conn.execute(
            "INSERT INTO load_runs (id, collection_id, started_at, plan_json, summary_json, series_json) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                run.id,
                run.collection_id,
                run.started_at,
                serde_json::to_string(&run.setup)?,
                serde_json::to_string(&summary)?,
                serde_json::to_string(&series)?
            ],
        )?;
        conn.execute(
            "DELETE FROM load_runs WHERE collection_id = ?1 AND id NOT IN ( \
                 SELECT id FROM load_runs WHERE collection_id = ?1 \
                 ORDER BY started_at DESC, rowid DESC LIMIT ?2)",
            params![
                run.collection_id,
                i64::try_from(KEPT_LOAD_RUNS).unwrap_or(i64::MAX)
            ],
        )?;
        Ok(())
    })
}

pub(crate) fn delete(conn: &Connection, id: &str) -> Result<(), DbError> {
    conn.execute("DELETE FROM load_runs WHERE id = ?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use rustman_core::domain::collection::Collection;
    use rustman_core::load::{LoadSetup, Profile};

    use super::*;

    fn seeded() -> (Connection, String) {
        let conn = crate::schema::open_in_memory().unwrap();
        let collection = Collection::new("c".to_owned());
        crate::collections::insert(&conn, &collection).unwrap();
        (conn, collection.id)
    }

    fn run(collection_id: &str, started_at: i64, requests: u64) -> StoredLoadRun {
        let summary = LoadSummary {
            requests,
            series: vec![SecondStats {
                second: 1,
                requests,
                ..SecondStats::default()
            }],
            ..LoadSummary::default()
        };
        let setup = LoadSetup {
            profile: Profile::Constant {
                vus: 3,
                duration_ms: 5_000,
            },
            think_time_ms: 0,
            scripts: false,
            env_id: String::new(),
            request_ids: vec!["r1".into()],
            thresholds: vec!["p95<500ms".into()],
        };
        StoredLoadRun::new(collection_id.to_owned(), started_at, setup, summary)
    }

    #[test]
    fn a_load_run_reads_back_whole_and_the_list_leaves_the_series_out() {
        let (conn, collection_id) = seeded();
        let stored = run(&collection_id, 10, 42);
        put(&conn, &stored).unwrap();

        assert_eq!(get(&conn, &stored.id).unwrap(), Some(stored.clone()));
        let listed = list(&conn, &collection_id).unwrap();
        assert_eq!(listed.len(), 1);
        assert!(listed[0].summary.series.is_empty());
        assert_eq!(listed[0].summary.requests, 42);
        assert_eq!(get(&conn, "gone").unwrap(), None);
    }

    #[test]
    fn only_the_newest_twenty_survive_and_deleting_the_collection_deletes_its_runs() {
        let (conn, collection_id) = seeded();
        for at in 0..25 {
            put(&conn, &run(&collection_id, at, 1)).unwrap();
        }
        let listed = list(&conn, &collection_id).unwrap();
        assert_eq!(listed.len(), KEPT_LOAD_RUNS);
        assert_eq!(listed[0].started_at, 24);
        assert_eq!(listed.last().unwrap().started_at, 5);

        conn.execute("DELETE FROM collections WHERE id = ?1", [&collection_id])
            .unwrap();
        assert!(list(&conn, &collection_id).unwrap().is_empty());
    }

    #[test]
    fn a_run_with_unreadable_json_is_left_out_not_fatal() {
        let (conn, collection_id) = seeded();
        put(&conn, &run(&collection_id, 1, 1)).unwrap();
        conn.execute(
            "INSERT INTO load_runs VALUES ('bad', ?1, 2, '{', '{}', '[]')",
            [&collection_id],
        )
        .unwrap();
        assert_eq!(list(&conn, &collection_id).unwrap().len(), 1);
    }
}
