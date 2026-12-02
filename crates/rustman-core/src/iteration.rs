//! Data files for a data-driven run: one iteration per row, each row's
//! columns becoming variables for that pass over the requests.

use serde_json::Value;

pub const MAX_ROWS: usize = 100_000;

/// One row of a data file: its columns in file order.
pub type Row = Vec<(String, String)>;

/// Where a run is among its passes, and the row it reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Iteration {
    /// Zero-based, as `pm.info.iteration` counts.
    pub index: usize,
    pub count: usize,
    pub data: Row,
}

/// Reads `text` as the rows of the file called `file_name`: JSON when the
/// name ends in `.json`, CSV otherwise.
pub fn parse(file_name: &str, text: &str) -> Result<Vec<Row>, String> {
    let rows = if file_name.to_ascii_lowercase().ends_with(".json") {
        parse_json(text)?
    } else {
        parse_csv(text)?
    };
    if rows.is_empty() {
        return Err("the data file has no rows".to_owned());
    }
    Ok(rows)
}

/// A header line, then one row per line. Fields may be quoted with `"`,
/// and a quoted field may hold commas, quotes (doubled) and line breaks.
pub fn parse_csv(text: &str) -> Result<Vec<Row>, String> {
    let records = records(text.strip_prefix('\u{feff}').unwrap_or(text))?;
    let mut records = records.into_iter();
    let Some(header) = records.next() else {
        return Ok(Vec::new());
    };
    let header: Vec<String> = header.into_iter().map(|h| h.trim().to_owned()).collect();
    if let Some(position) = header.iter().position(String::is_empty) {
        return Err(format!("column {} of the header has no name", position + 1));
    }
    for (index, name) in header.iter().enumerate() {
        if header[..index].contains(name) {
            return Err(format!("the header names the column '{name}' twice"));
        }
    }
    let mut rows = Vec::new();
    for (number, record) in records.enumerate() {
        if rows.len() >= MAX_ROWS {
            return Err(format!("the data file has more than {MAX_ROWS} rows"));
        }
        if record.len() > header.len() {
            return Err(format!(
                "row {} has {} fields but the header has {}",
                number + 1,
                record.len(),
                header.len()
            ));
        }
        let mut fields = record.into_iter();
        rows.push(
            header
                .iter()
                .map(|name| (name.clone(), fields.next().unwrap_or_default()))
                .collect(),
        );
    }
    Ok(rows)
}

fn records(text: &str) -> Result<Vec<Vec<String>>, String> {
    let mut records = Vec::new();
    let mut record = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut field_started = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    field.push('"');
                }
                '"' => quoted = false,
                c => field.push(c),
            }
            continue;
        }
        match c {
            '"' if field.is_empty() && !field_started => {
                quoted = true;
                field_started = true;
            }
            ',' => {
                record.push(std::mem::take(&mut field));
                field_started = false;
            }
            '\r' | '\n' => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                if field_started || !field.is_empty() || !record.is_empty() {
                    record.push(std::mem::take(&mut field));
                    records.push(std::mem::take(&mut record));
                }
                field_started = false;
            }
            c => {
                field.push(c);
                field_started = true;
            }
        }
        if records.len() > MAX_ROWS + 1 {
            return Err(format!("the data file has more than {MAX_ROWS} rows"));
        }
    }
    if quoted {
        return Err("a quoted field is never closed".to_owned());
    }
    if field_started || !field.is_empty() || !record.is_empty() {
        record.push(field);
        records.push(record);
    }
    Ok(records)
}

/// An array of objects. Strings are taken as written, numbers and booleans
/// as their JSON text, `null` as empty, and nested values as JSON text.
pub fn parse_json(text: &str) -> Result<Vec<Row>, String> {
    let value: Value = serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(text))
        .map_err(|e| format!("the data file is not valid JSON: {e}"))?;
    let Value::Array(items) = value else {
        return Err("the data file must be an array of objects".to_owned());
    };
    if items.len() > MAX_ROWS {
        return Err(format!("the data file has more than {MAX_ROWS} rows"));
    }
    items
        .into_iter()
        .enumerate()
        .map(|(index, item)| match item {
            Value::Object(map) => Ok(map
                .into_iter()
                .map(|(key, value)| (key, cell(&value)))
                .collect()),
            _ => Err(format!(
                "item {} of the data file is not an object",
                index + 1
            )),
        })
        .collect()
}

fn cell(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(pairs: &[(&str, &str)]) -> Row {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn csv_rows_follow_the_header() {
        let rows = parse_csv("name,age\nann,30\nbob,41\n").unwrap();
        assert_eq!(
            rows,
            vec![
                row(&[("name", "ann"), ("age", "30")]),
                row(&[("name", "bob"), ("age", "41")])
            ]
        );
    }

    #[test]
    fn csv_handles_quotes_line_breaks_crlf_bom_and_blank_lines() {
        let text = "\u{feff}a,b\r\n\"x,1\",\"say \"\"hi\"\"\"\r\n\r\n\"two\nlines\",\r\n";
        let rows = parse_csv(text).unwrap();
        assert_eq!(
            rows,
            vec![
                row(&[("a", "x,1"), ("b", "say \"hi\"")]),
                row(&[("a", "two\nlines"), ("b", "")]),
            ]
        );
    }

    #[test]
    fn csv_short_rows_are_padded_and_long_rows_are_an_error() {
        assert_eq!(
            parse_csv("a,b\n1\n").unwrap(),
            vec![row(&[("a", "1"), ("b", "")])]
        );
        assert!(parse_csv("a,b\n1,2,3\n").unwrap_err().contains("row 1"));
    }

    #[test]
    fn csv_rejects_a_bad_header_and_an_unclosed_quote() {
        assert!(parse_csv("a,,c\n1,2,3").unwrap_err().contains("column 2"));
        assert!(parse_csv("a,a\n1,2").unwrap_err().contains("twice"));
        assert!(parse_csv("a\n\"open").unwrap_err().contains("never closed"));
    }

    #[test]
    fn csv_without_a_final_newline_keeps_the_last_row() {
        assert_eq!(parse_csv("a\n1\n2").unwrap().len(), 2);
    }

    #[test]
    fn json_rows_keep_key_order_and_stringify_values() {
        let rows = parse_json(r#"[{"b":1,"a":"x","c":true,"d":null,"e":{"k":[1]}}]"#).unwrap();
        assert_eq!(
            rows,
            vec![row(&[
                ("b", "1"),
                ("a", "x"),
                ("c", "true"),
                ("d", ""),
                ("e", r#"{"k":[1]}"#)
            ])]
        );
    }

    #[test]
    fn json_must_be_an_array_of_objects() {
        assert!(parse_json("{}").unwrap_err().contains("array"));
        assert!(parse_json("[1]").unwrap_err().contains("item 1"));
        assert!(parse_json("[").unwrap_err().contains("not valid JSON"));
    }

    #[test]
    fn the_extension_picks_the_format_and_an_empty_file_is_an_error() {
        assert_eq!(parse("d.JSON", r#"[{"a":"1"}]"#).unwrap().len(), 1);
        assert_eq!(parse("d.csv", "a\n1").unwrap().len(), 1);
        assert!(parse("d.csv", "a\n").unwrap_err().contains("no rows"));
        assert!(parse("d.csv", "").unwrap_err().contains("no rows"));
    }

    #[test]
    fn too_many_rows_is_an_error() {
        let mut text = String::from("a\n");
        for _ in 0..=MAX_ROWS {
            text.push_str("1\n");
        }
        assert!(parse_csv(&text).unwrap_err().contains("more than"));
    }
}
