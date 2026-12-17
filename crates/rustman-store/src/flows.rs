use rusqlite::{Connection, params};
use rustman_core::flow::Flow;

use crate::error::DbError;

pub(crate) fn all(conn: &Connection) -> Result<Vec<Flow>, DbError> {
    let mut stmt =
        conn.prepare("SELECT id, flow_json FROM flows ORDER BY collection_id, sort_order, id")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut flows = Vec::new();
    for row in rows {
        let (id, json) = row?;
        match serde_json::from_str::<Flow>(&json) {
            Ok(flow) => flows.push(flow),
            Err(error) => eprintln!("rustman: flow {id} can't be read: {error}"),
        }
    }
    Ok(flows)
}

pub(crate) fn put(conn: &Connection, flow: &Flow) -> Result<(), DbError> {
    let json = serde_json::to_string(flow)?;
    conn.execute(
        "INSERT INTO flows (id, collection_id, name, flow_json, sort_order) \
         VALUES (?1, ?2, ?3, ?4, \
             (SELECT COALESCE(MAX(sort_order), -1) + 1 FROM flows WHERE collection_id = ?2)) \
         ON CONFLICT(id) DO UPDATE SET collection_id = excluded.collection_id, \
         name = excluded.name, flow_json = excluded.flow_json",
        params![flow.id, flow.collection_id, flow.name, json],
    )?;
    Ok(())
}

pub(crate) fn delete(conn: &Connection, id: &str) -> Result<(), DbError> {
    conn.execute("DELETE FROM flows WHERE id = ?1", params![id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use rustman_core::domain::collection::Collection;
    use rustman_core::flow::{Node, NodeKind};

    use super::*;

    fn flow(id: &str, collection: &str, name: &str) -> Flow {
        Flow {
            id: id.into(),
            collection_id: collection.into(),
            name: name.into(),
            nodes: vec![Node {
                id: "n".into(),
                name: "n".into(),
                kind: NodeKind::Stop,
                x: 1.0,
                y: 2.0,
            }],
            edges: Vec::new(),
            entry: "n".into(),
        }
    }

    fn conn_with_collection() -> Connection {
        let conn = crate::schema::open_in_memory().unwrap();
        crate::collections::insert(&conn, &Collection::new("c".into())).unwrap();
        conn
    }

    #[test]
    fn flows_keep_their_order_and_update_in_place() {
        let conn = conn_with_collection();
        let collection: String = conn
            .query_row("SELECT id FROM collections", [], |r| r.get(0))
            .unwrap();
        put(&conn, &flow("b", &collection, "second")).unwrap();
        put(&conn, &flow("a", &collection, "first")).unwrap();
        put(&conn, &flow("b", &collection, "renamed")).unwrap();
        let names: Vec<String> = all(&conn).unwrap().into_iter().map(|f| f.name).collect();
        assert_eq!(names, ["renamed", "first"]);
    }

    #[test]
    fn deleting_a_collection_deletes_its_flows_and_unreadable_rows_are_skipped() {
        let conn = conn_with_collection();
        let collection: String = conn
            .query_row("SELECT id FROM collections", [], |r| r.get(0))
            .unwrap();
        put(&conn, &flow("a", &collection, "a")).unwrap();
        conn.execute(
            "INSERT INTO flows (id, collection_id, name, flow_json, sort_order) VALUES ('bad', ?1, 'bad', '{', 9)",
            params![collection],
        )
        .unwrap();
        assert_eq!(all(&conn).unwrap().len(), 1);
        delete(&conn, "a").unwrap();
        put(&conn, &flow("c", &collection, "c")).unwrap();
        crate::collections::delete(&conn, &collection).unwrap();
        let left: i64 = conn
            .query_row("SELECT COUNT(*) FROM flows", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }
}
