//! Percent-encoding for URLs and query strings.

const HEX: &[u8; 16] = b"0123456789ABCDEF";

/// `s` with every byte outside RFC 3986's unreserved set percent-encoded,
/// the way curl's `--data-urlencode` does it.
pub fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push('%');
            out.push(char::from(HEX[usize::from(b >> 4)]));
            out.push(char::from(HEX[usize::from(b & 0x0f)]));
        }
    }
    out
}

/// `s` with only the characters that would break query parsing encoded, so
/// a URL rebuilt from the params table stays readable.
pub(crate) fn encode_query_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            ' ' => out.push_str("%20"),
            '&' => out.push_str("%26"),
            '=' => out.push_str("%3D"),
            '#' => out.push_str("%23"),
            '%' => out.push_str("%25"),
            '+' => out.push_str("%2B"),
            _ => out.push(c),
        }
    }
    out
}

/// `s` with `+` and `%XX` escapes decoded. A malformed escape, or one that
/// isn't part of a UTF-8 character, stays as written.
pub(crate) fn decode_query_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find(['%', '+']) {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        if let Some(after) = rest.strip_prefix('+') {
            out.push(' ');
            rest = after;
            continue;
        }
        let bytes = leading_escapes(rest);
        let (escapes, after) = rest.split_at((3 * bytes.len()).max(1));
        if bytes.is_empty() {
            out.push_str(escapes);
        } else {
            push_decoded(&mut out, &bytes, escapes);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The bytes of the `%XX` escapes at the start of `s`.
fn leading_escapes(s: &str) -> Vec<u8> {
    s.as_bytes()
        .as_chunks::<3>()
        .0
        .iter()
        .map_while(|&escape| match escape {
            [b'%', hi, lo] => Some((hex_digit(hi)? << 4) | hex_digit(lo)?),
            _ => None,
        })
        .collect()
}

/// Appends `bytes`, decoded from `escapes`, keeping the escape of every byte
/// that isn't part of a UTF-8 character.
fn push_decoded(out: &mut String, bytes: &[u8], escapes: &str) {
    let mut at = 0;
    for chunk in bytes.utf8_chunks() {
        out.push_str(chunk.valid());
        at += chunk.valid().len();
        let end = at + chunk.invalid().len();
        out.push_str(&escapes[3 * at..3 * end]);
        at = end;
    }
}

/// The byte range of the path in `url`: after the host, before any query or
/// fragment. A URL without a scheme starts with its host, unless it starts
/// with `/`.
fn path_range(url: &str) -> std::ops::Range<usize> {
    let end = url.find(['?', '#']).unwrap_or(url.len());
    let start = match url.find("://") {
        Some(i) if i < end => url[i + 3..end].find('/').map_or(end, |slash| i + 3 + slash),
        _ if url.starts_with('/') => 0,
        _ => url[..end].find('/').unwrap_or(end),
    };
    start..end
}

/// The path of `url` as written, without its query and fragment.
pub fn path_of(url: &str) -> &str {
    &url[path_range(url)]
}

/// The decoded names and values of a query string, in order.
pub fn parse_query(query: &str) -> Vec<(String, String)> {
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            (decode_query_component(name), decode_query_component(value))
        })
        .collect()
}

/// `segment` with its `%XX` escapes decoded; a `+` is a plus in a path.
pub(crate) fn decode_path_segment(segment: &str) -> String {
    decode_query_component(&segment.replace('+', "%2B"))
}

/// The name a path segment declares: `:id` is `id`.
fn path_variable_name(segment: &str) -> Option<&str> {
    let name = segment.strip_prefix(':')?;
    let valid = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'));
    valid.then_some(name)
}

/// The names of the `:name` path segments of `url`, first occurrence only, in
/// the order they appear.
pub fn path_variable_names(url: &str) -> Vec<String> {
    let path = &url[path_range(url)];
    let mut names: Vec<String> = Vec::new();
    for name in path.split('/').filter_map(path_variable_name) {
        if !names.iter().any(|known| known == name) {
            names.push(name.to_owned());
        }
    }
    names
}

/// `value` with the characters that would end or split a path segment
/// encoded. Existing `%XX` escapes stay as written.
fn encode_path_segment(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        let breaks_path = matches!(
            c,
            '/' | '?' | '#' | ' ' | '"' | '<' | '>' | '\\' | '^' | '`' | '{' | '}' | '|'
        );
        if breaks_path || c.is_ascii_control() || !c.is_ascii() {
            let mut buf = [0; 4];
            for byte in c.encode_utf8(&mut buf).bytes() {
                out.push('%');
                out.push(char::from(HEX[usize::from(byte >> 4)]));
                out.push(char::from(HEX[usize::from(byte & 0x0f)]));
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// `url` with each `:name` path segment replaced by the value `variables`
/// gives it. A name without a value stays as written.
pub fn apply_path_variables(url: &str, variables: &[(String, String)]) -> String {
    if variables.is_empty() {
        return url.to_owned();
    }
    let range = path_range(url);
    let path: Vec<String> = url[range.clone()]
        .split('/')
        .map(|segment| {
            path_variable_name(segment)
                .and_then(|name| variables.iter().find(|(key, _)| key == name))
                .map_or_else(
                    || segment.to_owned(),
                    |(_, value)| encode_path_segment(value),
                )
        })
        .collect();
    format!(
        "{}{}{}",
        &url[..range.start],
        path.join("/"),
        &url[range.end..]
    )
}

/// `url` split before its `#fragment`; the second part keeps the `#`.
pub(crate) fn split_fragment(url: &str) -> (&str, &str) {
    url.split_at(url.find('#').unwrap_or(url.len()))
}

fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_encode_keeps_only_unreserved_characters() {
        assert_eq!(percent_encode("a-b.c_d~e"), "a-b.c_d~e");
        assert_eq!(percent_encode("a b&c=d/é"), "a%20b%26c%3Dd%2F%C3%A9");
    }

    #[test]
    fn path_variable_names_come_from_the_path_only() {
        assert_eq!(
            path_variable_names("https://h.test:8080/a/:id/b/:name?x=:q#:f"),
            ["id", "name"]
        );
        assert_eq!(path_variable_names("localhost:3000/users/:id/:id"), ["id"]);
        assert_eq!(path_variable_names("{{base}}/users/:id"), ["id"]);
        assert_eq!(path_variable_names("/users/:id"), ["id"]);
        assert!(path_variable_names("https://h.test:8080").is_empty());
        assert!(path_variable_names("https://h.test/a:b/:/x").is_empty());
    }

    #[test]
    fn path_variables_replace_whole_segments_and_leave_the_rest() {
        let vars = vec![
            ("id".to_owned(), "42".to_owned()),
            ("name".to_owned(), "a b/c".to_owned()),
        ];
        assert_eq!(
            apply_path_variables("https://h.test:8080/u/:id/n/:name/:none?id=:id#:id", &vars),
            "https://h.test:8080/u/42/n/a%20b%2Fc/:none?id=:id#:id"
        );
        assert_eq!(
            apply_path_variables("https://h.test:8080", &vars),
            "https://h.test:8080"
        );
        assert_eq!(
            apply_path_variables("https://h.test/:id", &[]),
            "https://h.test/:id"
        );
    }

    #[test]
    fn malformed_escapes_stay_literal() {
        assert_eq!(decode_query_component("%zz%4"), "%zz%4");
        assert_eq!(decode_query_component("%ff"), "%ff");
        assert_eq!(decode_query_component("%"), "%");
    }

    #[test]
    fn each_escape_decodes_on_its_own() {
        assert_eq!(decode_query_component("a%FF+b%20c%2B"), "a%FF b c+");
        assert_eq!(decode_query_component("caf%C3%A9%C3"), "café%C3");
        assert_eq!(decode_query_component("%E2%82%AC%e9x"), "€%e9x");
        assert_eq!(decode_query_component("%41%E9%42"), "A%E9B");
    }
}
