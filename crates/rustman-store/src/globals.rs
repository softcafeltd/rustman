use rusqlite::{Connection, OptionalExtension, params};
use rustman_core::domain::variable::Variable;

use crate::error::DbError;
use crate::vault::Sealer;

pub(crate) fn load(conn: &Connection) -> Result<Vec<Variable>, DbError> {
    let json: Option<String> = conn
        .query_row("SELECT variables_json FROM globals WHERE id = 1", [], |r| {
            r.get(0)
        })
        .optional()?;
    let mut variables = json.map_or_else(Vec::new, |json| {
        serde_json::from_str(&json).unwrap_or_else(|e| {
            eprintln!("rustman: the global variables are unreadable: {e}");
            Vec::new()
        })
    });
    Sealer::for_connection(conn).open_variables(&mut variables);
    Ok(variables)
}

pub(crate) fn save(conn: &Connection, variables: &[Variable]) -> Result<(), DbError> {
    let json = Sealer::for_connection(conn).variables_json(variables)?;
    conn.execute(
        "INSERT INTO globals (id, variables_json) VALUES (1, ?1)
         ON CONFLICT(id) DO UPDATE SET variables_json = excluded.variables_json",
        params![json],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globals_round_trip_and_start_empty() {
        let conn = crate::schema::open_in_memory().unwrap();
        assert!(load(&conn).unwrap().is_empty());
        let mut variable = Variable::new_empty();
        variable.key = "tenant".into();
        variable.value = "acme".into();
        variable.current = Some("mine".into());
        save(&conn, std::slice::from_ref(&variable)).unwrap();
        save(&conn, std::slice::from_ref(&variable)).unwrap();
        assert_eq!(load(&conn).unwrap(), [variable]);
    }
}
