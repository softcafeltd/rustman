//! `{{…}}` in a saved example: dynamic variables and parts of the call.

use serde_json::Value;

use super::Incoming;
use crate::dynamic;
use crate::json_path::JsonPath;

/// What a template can read of the call it answers.
pub(super) struct Call<'a> {
    pub(super) incoming: &'a Incoming,
    path: &'a [(String, String)],
    body: Option<Value>,
}

impl<'a> Call<'a> {
    pub(super) fn new(incoming: &'a Incoming, path: &'a [(String, String)]) -> Self {
        Self {
            incoming,
            path,
            body: serde_json::from_slice(&incoming.body).ok(),
        }
    }

    /// The first value `path` finds in the call's JSON body.
    pub(super) fn body_value(&self, path: &str) -> Result<Option<&Value>, String> {
        let path = path.trim();
        let query = if path.starts_with('$') {
            path.to_owned()
        } else {
            format!("$.{path}")
        };
        let query = JsonPath::parse(&query)
            .map_err(|error| format!("{path} is not a JSONPath: {}", error.message))?;
        Ok(self
            .body
            .as_ref()
            .and_then(|body| query.select(body).items.first().map(|found| found.value)))
    }

    /// The value of the placeholder `name`: `None` for one that is not the
    /// mock's to fill in, `Null` for a part the call does not have.
    fn value(&self, name: &str) -> Result<Option<Value>, String> {
        if name.starts_with('$') {
            return dynamic::resolve(name)
                .map(|value| Some(Value::String(value)))
                .ok_or_else(|| format!("there is no dynamic variable {name}"));
        }
        let Some(part) = name.strip_prefix("request.") else {
            return Ok(None);
        };
        let text = |found: Option<&str>| Some(found.map_or(Value::Null, Value::from));
        let (source, key) = part.split_once('.').unwrap_or((part, ""));
        match source {
            "path" if !key.is_empty() => Ok(text(find(self.path, key))),
            "query" if !key.is_empty() => Ok(text(find(&self.incoming.query, key))),
            "header" if !key.is_empty() => Ok(text(self.incoming.header(key))),
            "body" if key.is_empty() => {
                Ok(Some(self.body.clone().unwrap_or_else(|| {
                    Value::from(String::from_utf8_lossy(&self.incoming.body))
                })))
            }
            "body" => Ok(Some(self.body_value(key)?.cloned().unwrap_or(Value::Null))),
            _ => Err(format!(
                "{name} is unknown; use request.path.<name>, request.query.<name>, request.header.<name> or request.body.<JSONPath>"
            )),
        }
    }
}

fn find<'a>(pairs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    pairs
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// A JSON value as text to compare or insert: a string without its quotes.
pub(super) fn plain(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// `text` with its placeholders filled in from `call`. In JSON, a value
/// inside a string is escaped, and one outside is written as JSON.
pub(super) fn render(text: &str, call: &Call<'_>, is_json: bool) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut in_string = false;
    while let Some(start) = rest.find("{{") {
        let (before, placeholder) = rest.split_at(start);
        in_string = ends_in_string(before, in_string);
        out.push_str(before);
        let Some(end) = placeholder.find("}}") else {
            rest = placeholder;
            break;
        };
        let name = placeholder[2..end].trim();
        match call.value(name)? {
            None => out.push_str(&placeholder[..end + 2]),
            Some(value) if !is_json => out.push_str(&plain(&value)),
            Some(value) if in_string => {
                let quoted = Value::String(plain(&value)).to_string();
                out.push_str(&quoted[1..quoted.len() - 1]);
            }
            Some(value) => out.push_str(&outside_string(&value)),
        }
        rest = &placeholder[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

/// `value` as a JSON value of its own. Text that is a number, `true` or
/// `false`, as paths and queries carry them, is written without quotes.
fn outside_string(value: &Value) -> String {
    if let Value::String(text) = value
        && let Ok(scalar @ (Value::Number(_) | Value::Bool(_))) = serde_json::from_str(text)
    {
        return scalar.to_string();
    }
    value.to_string()
}

fn ends_in_string(json: &str, mut in_string: bool) -> bool {
    let mut escaped = false;
    for byte in json.bytes() {
        match byte {
            _ if escaped => escaped = false,
            b'\\' if in_string => escaped = true,
            b'"' => in_string = !in_string,
            _ => {}
        }
    }
    in_string
}

#[cfg(test)]
mod tests {
    use super::*;

    fn incoming(body: &str) -> Incoming {
        Incoming {
            method: "POST".into(),
            path: "/users/7".into(),
            query: vec![("q".into(), "a \"b\"".into())],
            headers: vec![("X-Trace".into(), "t-1".into())],
            body: body.as_bytes().to_vec(),
        }
    }

    fn rendered(text: &str, body: &str, is_json: bool) -> Result<String, String> {
        let path = [("id".to_owned(), "7".to_owned())];
        let incoming = incoming(body);
        render(text, &Call::new(&incoming, &path), is_json)
    }

    #[test]
    fn parts_of_the_call_are_filled_in() {
        assert_eq!(
            rendered(
                "{{request.path.id}} {{ request.header.x-trace }} {{request.query.q}} {{request.query.none}}|{{request.body.user.tags[1]}}|{{other}}",
                r#"{"user":{"tags":["a","b"]}}"#,
                false
            )
            .unwrap(),
            r#"7 t-1 a "b" |b|{{other}}"#
        );
        assert_eq!(
            rendered("{{request.body}}", "plain", false).unwrap(),
            "plain"
        );
    }

    #[test]
    fn json_stays_valid_whatever_the_call_holds() {
        let text = r#"{"\"id":{{request.path.id}},"q":"<{{request.query.q}}>","tags":{{request.body.tags}},"none":{{request.body.none}},"name":{{request.body.name}}}"#;
        let out = rendered(text, r#"{"tags":[1,"x"],"name":"Ada"}"#, true).unwrap();
        let value: Value = serde_json::from_str(&out).expect("valid JSON");
        assert_eq!(
            value,
            serde_json::json!({
                "\"id": 7, "q": "<a \"b\">", "tags": [1, "x"], "none": null, "name": "Ada"
            })
        );
    }

    #[test]
    fn each_guid_is_new_and_a_mistake_is_named() {
        let ids = rendered("{{$guid}} {{$guid}}", "", false).unwrap();
        let (first, second) = ids.split_once(' ').unwrap();
        assert_ne!(first, second);
        for (text, reason) in [
            ("{{$nope}}", "$nope"),
            ("{{request.cookie.a}}", "request.cookie.a"),
            ("{{request.body.a[}}", "JSONPath"),
        ] {
            let error = rendered(text, "{}", false).unwrap_err();
            assert!(error.contains(reason), "{error}");
        }
        assert_eq!(rendered("a {{ b", "", false).unwrap(), "a {{ b");
    }
}
