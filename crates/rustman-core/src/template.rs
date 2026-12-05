//! `{{variable}}` expansion and the URL a request is actually sent to.

use std::net::IpAddr;
use std::ops::Range;

use crate::domain::environment::AppEnvironment;

/// `text` with every `{{name}}` that `env` defines replaced by its value, and
/// every built-in `{{$name}}` generated.
/// Whitespace inside the braces is ignored; unknown names and unclosed
/// braces stay literal. As in Postman, a name holds no braces, so a stray
/// `{{` can't swallow the placeholder after it, and `{{{a}}}` is `{`, `a`'s
/// value, then `}`.
pub fn substitute(text: &str, env: Option<&AppEnvironment>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((span, name)) = next_placeholder(rest) {
        out.push_str(&rest[..span.start]);
        let defined = env.and_then(|env| env.variables.get(name).cloned());
        match defined.or_else(|| crate::dynamic::resolve(name)) {
            Some(value) => out.push_str(&value),
            None => out.push_str(&rest[span.clone()]),
        }
        rest = &rest[span.end..];
    }
    out.push_str(rest);
    out
}

/// The names of `{{name}}` placeholders in `text` that `env` does not
/// define and that are not built-in `{{$name}}` variables, in order of
/// first appearance, each once.
pub fn unresolved_names(text: &str, env: Option<&AppEnvironment>) -> Vec<String> {
    let mut names = Vec::new();
    collect_unresolved(text, env, &mut names);
    names
}

pub(crate) fn collect_unresolved(
    text: &str,
    env: Option<&AppEnvironment>,
    names: &mut Vec<String>,
) {
    let mut rest = text;
    while let Some((span, name)) = next_placeholder(rest) {
        let defined = env.is_some_and(|env| env.variables.contains_key(name));
        if !name.is_empty()
            && !defined
            && !crate::dynamic::is_dynamic(name)
            && !names.iter().any(|known| known == name)
        {
            names.push(name.to_owned());
        }
        rest = &rest[span.end..];
    }
}

pub fn variable_spans(text: &str) -> Vec<(Range<usize>, String)> {
    let mut spans = Vec::new();
    let mut offset = 0;
    while let Some((span, name)) = next_placeholder(&text[offset..]) {
        if !name.is_empty() {
            spans.push((offset + span.start..offset + span.end, name.to_owned()));
        }
        offset += span.end;
    }
    spans
}

/// The name typed so far when `before_cursor` ends inside an unclosed
/// `{{`: the text after the last `{{`, leading whitespace dropped, when it
/// holds no brace. `None` when the cursor is not in a placeholder.
pub fn open_placeholder(before_cursor: &str) -> Option<&str> {
    let start = before_cursor.rfind("{{")? + 2;
    let typed = &before_cursor[start..];
    (!typed.contains(['{', '}'])).then(|| typed.trim_start())
}

/// The names worth offering for a placeholder that starts with `typed`:
/// those starting with it (any case) first, then those containing it, each
/// group sorted, at most `limit`.
pub fn completions<'a>(
    typed: &str,
    names: impl IntoIterator<Item = &'a str>,
    limit: usize,
) -> Vec<&'a str> {
    let needle = typed.to_lowercase();
    let mut starts: Vec<&str> = Vec::new();
    let mut contains: Vec<&str> = Vec::new();
    for name in names {
        let lower = name.to_lowercase();
        if lower == needle {
            continue;
        }
        if lower.starts_with(&needle) {
            starts.push(name);
        } else if lower.contains(&needle) {
            contains.push(name);
        }
    }
    starts.sort_unstable();
    starts.dedup();
    contains.sort_unstable();
    contains.dedup();
    starts.into_iter().chain(contains).take(limit).collect()
}

/// Whether `text` is only `{{name}}` placeholders, at least one, and
/// whitespace: a reference to values kept elsewhere rather than a value.
pub fn is_only_placeholders(text: &str) -> bool {
    let mut rest = text;
    let mut any = false;
    while let Some((span, name)) = next_placeholder(rest) {
        if name.is_empty() || !rest[..span.start].trim().is_empty() {
            return false;
        }
        any = true;
        rest = &rest[span.end..];
    }
    any && rest.trim().is_empty()
}

/// Where the first `{{name}}` in `text` is, and its name, trimmed.
fn next_placeholder(text: &str) -> Option<(Range<usize>, &str)> {
    let mut from = 0;
    while let Some(i) = text[from..].find("{{") {
        let start = from + i;
        let after = &text[start + 2..];
        let name_len = after.find(['{', '}']).unwrap_or(after.len());
        if after[name_len..].starts_with("}}") {
            return Some((start..start + name_len + 4, after[..name_len].trim()));
        }
        from = start + 1;
    }
    None
}

/// The URL as sent: variables expanded first, then `http://` (localhost,
/// loopback and private addresses) or `https://` added when no scheme is
/// left.
///
/// Expansion has to come first because a variable may carry the scheme
/// itself (`{{base}}/x` with `base = https://api.example.com`).
pub fn resolve_url(raw_url: &str, env: Option<&AppEnvironment>) -> String {
    let url = substitute(raw_url, env);
    let url = url.trim();
    if url.is_empty() {
        return String::new();
    }
    for scheme in ["http://", "https://", "ws://", "wss://"] {
        if let Some(prefix) = url.get(..scheme.len())
            && prefix.eq_ignore_ascii_case(scheme)
        {
            return format!("{scheme}{}", &url[scheme.len()..]);
        }
    }
    let scheme = if is_local(host(url)) { "http" } else { "https" };
    format!("{scheme}://{url}")
}

/// The host of a URL that has no scheme, without its user, port or the
/// brackets around an IPv6 address.
fn host(url: &str) -> &str {
    let authority = url.split(['/', '?', '#']).next().unwrap_or(url);
    let host_and_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    match host_and_port.strip_prefix('[') {
        Some(bracketed) => bracketed.split_once(']').map_or(bracketed, |(ip, _)| ip),
        None => host_and_port.split(':').next().unwrap_or(host_and_port),
    }
}

/// `localhost` and its subdomains, loopback addresses, and the private
/// ranges `10/8`, `172.16/12`, `192.168/16` and `fc00::/7`.
fn is_local(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    if host == "localhost" || host.ends_with(".localhost") {
        return true;
    }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private(),
        Ok(IpAddr::V6(ip)) => ip.is_loopback() || ip.is_unique_local(),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_placeholder_is_found_only_before_its_closing_braces() {
        assert_eq!(open_placeholder("https://{{ba"), Some("ba"));
        assert_eq!(open_placeholder("{{"), Some(""));
        assert_eq!(open_placeholder("{{ to"), Some("to"));
        assert_eq!(open_placeholder("{{base}}/x"), None);
        assert_eq!(open_placeholder("{{a}}/{{b"), Some("b"));
        assert_eq!(open_placeholder("{{a}"), None);
        assert_eq!(open_placeholder("plain"), None);
        assert_eq!(open_placeholder("é{{é"), Some("é"));
    }

    #[test]
    fn completions_put_prefix_matches_first_and_skip_an_exact_match() {
        let names = [
            "token",
            "base_url",
            "auth_token",
            "TOKEN_TYPE",
            "region",
            "token",
        ];
        assert_eq!(
            completions("tok", names, 10),
            ["TOKEN_TYPE", "token", "auth_token"]
        );
        assert_eq!(completions("", names, 2), ["TOKEN_TYPE", "auth_token"]);
        assert!(completions("token", ["token"], 10).is_empty());
        assert!(completions("zzz", names, 10).is_empty());
    }

    #[test]
    fn variable_spans_cover_each_placeholder_with_its_trimmed_name() {
        let text = "é/{{ host }}/{{a}}{{a}}?x={{}}&y={{ unclosed {{{b}}}";
        let spans = variable_spans(text);
        let seen: Vec<(&str, &str)> = spans
            .iter()
            .map(|(r, n)| (&text[r.clone()], n.as_str()))
            .collect();
        assert_eq!(
            seen,
            [
                ("{{ host }}", "host"),
                ("{{a}}", "a"),
                ("{{a}}", "a"),
                ("{{b}}", "b")
            ]
        );
        assert!(variable_spans("no braces { } {{ open").is_empty());
    }

    #[test]
    fn unresolved_names_are_listed_once_in_order_without_dynamic_ones() {
        let env = env(&[("host", "a.test")]);
        assert_eq!(
            unresolved_names(
                "{{ host }}/{{token}}/{{$guid}}/{{region}}?t={{token}}&x={{}}",
                Some(&env)
            ),
            ["token", "region"]
        );
        assert_eq!(unresolved_names("{{a}}", None), ["a"]);
        assert!(unresolved_names("no braces { } {{ unclosed", Some(&env)).is_empty());
        assert_eq!(unresolved_names("{{{a}}}", None), ["a"]);
        assert!(
            unresolved_names(
                "{{$timestamp}}{{$randomInt}}{{$isoTimestamp}}{{$randomUUID}}",
                None
            )
            .is_empty()
        );
        assert_eq!(unresolved_names("{{$notBuiltIn}}", None), ["$notBuiltIn"]);
    }

    fn env(vars: &[(&str, &str)]) -> AppEnvironment {
        AppEnvironment {
            id: "test".to_owned(),
            name: "test".to_owned(),
            variables: vars
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            is_active: true,
            ..Default::default()
        }
    }

    #[test]
    fn dynamic_variables_expand_with_or_without_an_environment() {
        let guid = substitute("id={{$guid}}", None);
        assert!(guid.starts_with("id=") && !guid.contains("{{"), "{guid}");
        assert_eq!(substitute("{{ $timestamp }}", Some(&env(&[]))).len(), 10);
        assert_eq!(substitute("{{$unknown}}", None), "{{$unknown}}");
    }

    #[test]
    fn a_defined_variable_beats_a_dynamic_one() {
        assert_eq!(
            substitute("{{$guid}}", Some(&env(&[("$guid", "fixed")]))),
            "fixed"
        );
    }

    #[test]
    fn only_placeholders_make_a_reference() {
        for reference in ["{{token}}", " {{ a }} {{b}} ", "{{a}}{{b}}"] {
            assert!(is_only_placeholders(reference), "{reference:?}");
        }
        for value in [
            "",
            "  ",
            "s3cret",
            "Bearer {{token}}",
            "{{a}}x",
            "{{}}",
            "{{a}",
            "{{{a}}}",
        ] {
            assert!(!is_only_placeholders(value), "{value:?}");
        }
    }

    #[test]
    fn variable_supplied_host_gets_one_scheme() {
        let e = env(&[
            ("API_BACKEND", "api.www.visitdenmark.com"),
            ("GRAPHQL", "e9e32dbc-0bae-4278-b349-1bcdecb53f7d"),
        ]);
        assert_eq!(
            resolve_url("{{API_BACKEND}}/graphql/{{GRAPHQL}}", Some(&e)),
            "https://api.www.visitdenmark.com/graphql/e9e32dbc-0bae-4278-b349-1bcdecb53f7d"
        );
    }

    #[test]
    fn scheme_inside_the_variable_is_honoured() {
        let e = env(&[
            ("API_BACKEND", "https://api.www.visitdenmark.com"),
            ("GRAPHQL", "abc"),
        ]);
        assert_eq!(
            resolve_url("{{API_BACKEND}}/graphql/{{GRAPHQL}}", Some(&e)),
            "https://api.www.visitdenmark.com/graphql/abc"
        );
    }

    #[test]
    fn schemeless_urls_get_a_scheme_by_host() {
        assert_eq!(
            resolve_url("api.example.com/x", None),
            "https://api.example.com/x"
        );
        assert_eq!(
            resolve_url("localhost:8899/x", None),
            "http://localhost:8899/x"
        );
        assert_eq!(resolve_url("10.0.0.7/x", None), "http://10.0.0.7/x");
        assert_eq!(resolve_url("  wss://x.io  ", None), "wss://x.io");
    }

    #[test]
    fn a_typed_scheme_is_recognised_in_any_case() {
        for (typed, sent) in [
            ("HTTPS://x.io", "https://x.io"),
            ("Http://localhost", "http://localhost"),
            ("WSS://x.io/ws", "wss://x.io/ws"),
            ("https://x.io/A", "https://x.io/A"),
        ] {
            assert_eq!(resolve_url(typed, None), sent);
        }
        assert_eq!(resolve_url("дом.рф", None), "https://дом.рф");
    }

    #[test]
    fn only_local_hosts_get_plain_http() {
        for local in [
            "LOCALHOST:3000",
            "api.localhost/x",
            "127.1.2.3",
            "192.168.1.20:80/x",
            "172.31.255.255",
            "me:pw@10.1.1.1/x",
            "[::1]/x",
            "[fd12::7]:8080",
        ] {
            assert!(resolve_url(local, None).starts_with("http://"), "{local}");
        }
        for public in [
            "172.32.0.1",
            "192.169.0.1",
            "11.0.0.1",
            "localhost.example.com",
            "127.example.com",
            "[2001:db8::1]",
            "10.0.0.1@evil.example",
        ] {
            assert!(
                resolve_url(public, None).starts_with("https://"),
                "{public}"
            );
        }
    }
}
