//! What the capture proxy changes in the calls that pass through it.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{is_empty_list, is_listed_host};
use crate::secrets::is_credential_header;

/// The longest a rule may hold a call back.
pub const MAX_DELAY_MS: u32 = 60_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyRule {
    pub id: String,
    #[serde(skip)]
    pub enabled: bool,
    #[serde(default)]
    pub calls: CallMatch,
    pub action: RuleAction,
}

/// The calls a rule is for. What is left empty matches every call.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CallMatch {
    /// Written like an environment's allowed hosts.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hosts: String,
    /// The path without its query, `*` for any text.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub path: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub method: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageSide {
    #[default]
    Request,
    Response,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RuleAction {
    /// Holds the call until the user lets it go on.
    Breakpoint {
        request: bool,
        response: bool,
    },
    /// Sends the call to another address. A path in it replaces the call's,
    /// its `*` standing for what the rule's first `*` matched.
    MapRemote {
        to: String,
    },
    /// Answers from a file, without calling the server.
    MapFile {
        path: String,
        status: u16,
    },
    /// Answers like the mock of a collection, without calling the server.
    MapMock {
        collection_id: String,
    },
    SetHeader {
        side: MessageSide,
        name: String,
        value: String,
    },
    RemoveHeader {
        side: MessageSide,
        name: String,
    },
    Delay {
        ms: u32,
    },
}

impl ProxyRule {
    /// A header value the rule holds that is a credential.
    pub fn secret_mut(&mut self) -> Option<&mut String> {
        match &mut self.action {
            RuleAction::SetHeader { name, value, .. } if is_credential_header(name) => Some(value),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeaderEdit {
    Set(String, String),
    Remove(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalAnswer {
    File { path: String, status: u16 },
    Mock { collection_id: String },
}

/// What the rules do to one call.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RulePlan {
    pub delay: Duration,
    pub request_headers: Vec<HeaderEdit>,
    pub response_headers: Vec<HeaderEdit>,
    /// Where the call goes instead.
    pub url: Option<String>,
    pub local: Option<LocalAnswer>,
    pub pause_request: bool,
    pub pause_response: bool,
}

impl RulePlan {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// What was done to the call, for its capture.
    pub fn summary(&self) -> Option<String> {
        let mut done = Vec::new();
        match (&self.local, &self.url) {
            (Some(LocalAnswer::File { path, .. }), _) => done.push(format!("answered from {path}")),
            (Some(LocalAnswer::Mock { .. }), _) => done.push("answered by a mock".to_owned()),
            (None, Some(url)) => done.push(format!("sent to {url}")),
            (None, None) => {}
        }
        for (edits, side) in [
            (&self.request_headers, "request"),
            (&self.response_headers, "response"),
        ] {
            done.extend(edits.iter().map(|edit| match edit {
                HeaderEdit::Set(name, _) => format!("{side} header {name} set"),
                HeaderEdit::Remove(name) => format!("{side} header {name} removed"),
            }));
        }
        if !self.delay.is_zero() {
            done.push(format!("delayed {} ms", self.delay.as_millis()));
        }
        (!done.is_empty()).then(|| format!("Changed by rules: {}", done.join(", ")))
    }
}

/// Everything the enabled ones of `rules` do to a call, in their order. The
/// first rule that maps the call decides where its answer comes from; delays
/// add up.
pub fn plan(rules: &[ProxyRule], method: &str, url: &str) -> RulePlan {
    let mut plan = RulePlan::default();
    let Some(call) = Call::of(method, url) else {
        return plan;
    };
    let mut delay_ms = 0_u32;
    for rule in rules.iter().filter(|rule| rule.enabled) {
        let Some(wildcard) = call.matched_by(&rule.calls) else {
            continue;
        };
        let is_mapped = plan.url.is_some() || plan.local.is_some();
        match &rule.action {
            RuleAction::Breakpoint { request, response } => {
                plan.pause_request |= *request;
                plan.pause_response |= *response;
            }
            RuleAction::MapRemote { to } if !is_mapped => plan.url = call.sent_to(to, wildcard),
            RuleAction::MapFile { path, status } if !is_mapped => {
                plan.local = Some(LocalAnswer::File {
                    path: path.clone(),
                    status: *status,
                });
            }
            RuleAction::MapMock { collection_id } if !is_mapped => {
                plan.local = Some(LocalAnswer::Mock {
                    collection_id: collection_id.clone(),
                });
            }
            RuleAction::MapRemote { .. }
            | RuleAction::MapFile { .. }
            | RuleAction::MapMock { .. } => {}
            RuleAction::SetHeader { side, name, value } => {
                plan.edits(*side)
                    .push(HeaderEdit::Set(name.clone(), value.clone()));
            }
            RuleAction::RemoveHeader { side, name } => {
                plan.edits(*side).push(HeaderEdit::Remove(name.clone()));
            }
            RuleAction::Delay { ms } => delay_ms = delay_ms.saturating_add(*ms),
        }
    }
    plan.delay = Duration::from_millis(delay_ms.min(MAX_DELAY_MS).into());
    plan
}

impl RulePlan {
    fn edits(&mut self, side: MessageSide) -> &mut Vec<HeaderEdit> {
        match side {
            MessageSide::Request => &mut self.request_headers,
            MessageSide::Response => &mut self.response_headers,
        }
    }
}

struct Call<'a> {
    method: &'a str,
    scheme: &'a str,
    host: &'a str,
    path: &'a str,
    /// With its `?`, or empty.
    query: &'a str,
}

impl<'a> Call<'a> {
    fn of(method: &'a str, url: &'a str) -> Option<Self> {
        let (scheme, rest) = url.split_once("://")?;
        let start = rest.find(['/', '?']).unwrap_or(rest.len());
        let (authority, target) = rest.split_at(start);
        let split = target.find('?').unwrap_or(target.len());
        let (path, query) = target.split_at(split);
        Some(Self {
            method,
            scheme,
            host: authority
                .rsplit_once('@')
                .map_or(authority, |(_, host)| host),
            path: if path.is_empty() { "/" } else { path },
            query,
        })
    }

    /// What the rule's first `*` stands for, empty without one, or `None`
    /// when the rule isn't for this call.
    fn matched_by(&self, calls: &CallMatch) -> Option<&'a str> {
        let method = calls.method.trim();
        if !method.is_empty() && !method.eq_ignore_ascii_case(self.method) {
            return None;
        }
        if !is_empty_list(&calls.hosts) && !is_listed_host(&calls.hosts, self.host) {
            return None;
        }
        match calls.path.trim() {
            "" => Some(self.path.trim_start_matches('/')),
            pattern => first_wildcard(pattern, self.path),
        }
    }

    fn sent_to(&self, to: &str, wildcard: &str) -> Option<String> {
        let to = to.trim();
        if to.is_empty() {
            return None;
        }
        let (scheme, rest) = to.split_once("://").unwrap_or((self.scheme, to));
        let start = rest.find(['/', '?']).unwrap_or(rest.len());
        let (authority, target) = rest.split_at(start);
        let target = target.trim_end_matches('/');
        let mut url = format!("{scheme}://{authority}");
        if target.is_empty() {
            url.push_str(self.path);
        } else {
            url.push_str(&target.replacen('*', wildcard, 1));
        }
        if !target.contains('?') {
            url.push_str(self.query);
        }
        Some(url)
    }
}

/// The text the first `*` of `pattern` stands for in `text`, empty when it
/// has none, or `None` when it doesn't match. Never backtracks: each piece
/// between two `*` is taken at the first place it fits.
fn first_wildcard<'a>(pattern: &str, text: &'a str) -> Option<&'a str> {
    let mut pieces = pattern.split('*');
    let start = pieces.next().unwrap_or_default();
    let rest = text.strip_prefix(start)?;
    let Some(end) = pieces.next_back() else {
        return rest.is_empty().then_some("");
    };
    let mut rest = rest.strip_suffix(end)?;
    let mut first = None;
    for piece in pieces {
        let at = rest.find(piece)?;
        first.get_or_insert(&rest[..at]);
        rest = &rest[at + piece.len()..];
    }
    Some(first.unwrap_or(rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(hosts: &str, path: &str, method: &str, action: RuleAction) -> ProxyRule {
        ProxyRule {
            id: "r".into(),
            enabled: true,
            calls: CallMatch {
                hosts: hosts.into(),
                path: path.into(),
                method: method.into(),
            },
            action,
        }
    }

    fn remote(path: &str, to: &str) -> ProxyRule {
        rule("", path, "", RuleAction::MapRemote { to: to.into() })
    }

    #[test]
    fn a_pattern_matches_whole_paths_and_gives_its_first_wildcard() {
        for (pattern, text, wanted) in [
            ("/a", "/a", Some("")),
            ("/a", "/ab", None),
            ("/a/*", "/a/b/c", Some("b/c")),
            ("/a/*", "/a/", Some("")),
            ("/a/*", "/a", None),
            ("*", "/x", Some("/x")),
            ("*/items/*", "/v1/items/7", Some("/v1")),
            ("/a*b*c", "/a1b2c", Some("1")),
            ("/a*b*c", "/a1c", None),
            ("/ab*ba", "/aba", None),
            ("/*.json", "/x/y.json", Some("x/y")),
            ("/a**", "/abc", Some("")),
            ("/\u{e9}*", "/\u{e9}\u{e9}", Some("\u{e9}")),
        ] {
            assert_eq!(first_wildcard(pattern, text), wanted, "{pattern} on {text}");
        }
    }

    #[test]
    fn a_rule_is_for_the_hosts_path_and_method_it_names() {
        let delay = RuleAction::Delay { ms: 5 };
        let applies =
            |rule: ProxyRule, method: &str, url: &str| !plan(&[rule], method, url).is_empty();
        let all = || rule("", "", "", delay.clone());
        assert!(applies(all(), "GET", "http://a.test"));
        assert!(!applies(
            ProxyRule {
                enabled: false,
                ..all()
            },
            "GET",
            "http://a.test"
        ));
        let one = || rule("*.shop.test", "/v1/*", "post", delay.clone());
        assert!(applies(
            one(),
            "POST",
            "https://API.shop.test:8443/v1/items?x=/no"
        ));
        assert!(!applies(one(), "GET", "https://api.shop.test/v1/items"));
        assert!(!applies(one(), "POST", "https://api.shop.test/v2/v1/"));
        assert!(!applies(one(), "POST", "https://other.test/v1/items"));
        assert!(
            !applies(all(), "GET", "a.test:443"),
            "a tunnel has no calls"
        );
    }

    #[test]
    fn a_call_is_sent_to_another_address() {
        let sent = |rule: ProxyRule, url: &str| plan(&[rule], "GET", url).url.unwrap();
        let call = "https://api.test/v1/items/7?x=1";
        for (path, to, wanted) in [
            (
                "",
                "http://localhost:3000",
                "http://localhost:3000/v1/items/7?x=1",
            ),
            (
                "",
                "localhost:3000/",
                "https://localhost:3000/v1/items/7?x=1",
            ),
            (
                "/v1/*",
                "http://b.test/v2/*",
                "http://b.test/v2/items/7?x=1",
            ),
            ("/v1/*", "http://b.test/fixed", "http://b.test/fixed?x=1"),
            ("/v1/*", "http://b.test/*?y=2", "http://b.test/items/7?y=2"),
            (
                "",
                "http://b.test/base/*",
                "http://b.test/base/v1/items/7?x=1",
            ),
        ] {
            assert_eq!(sent(remote(path, to), call), wanted, "{path} to {to}");
        }
        assert_eq!(
            sent(remote("", "http://b.test"), "http://a.test?q=1"),
            "http://b.test/?q=1"
        );
        assert!(plan(&[remote("", " ")], "GET", call).is_empty());
    }

    #[test]
    fn the_first_mapping_wins_and_the_rest_adds_up() {
        let set = |side, name: &str| {
            rule(
                "",
                "",
                "",
                RuleAction::SetHeader {
                    side,
                    name: name.into(),
                    value: "v".into(),
                },
            )
        };
        let rules = [
            set(MessageSide::Request, "X-A"),
            rule(
                "",
                "",
                "",
                RuleAction::MapFile {
                    path: "a.json".into(),
                    status: 418,
                },
            ),
            remote("", "http://b.test"),
            rule("", "", "", RuleAction::Delay { ms: 50_000 }),
            rule("", "", "", RuleAction::Delay { ms: 50_000 }),
            rule(
                "",
                "",
                "",
                RuleAction::Breakpoint {
                    request: false,
                    response: true,
                },
            ),
            rule(
                "",
                "",
                "",
                RuleAction::RemoveHeader {
                    side: MessageSide::Response,
                    name: "Server".into(),
                },
            ),
        ];
        let plan = plan(&rules, "GET", "http://a.test/");
        assert_eq!(plan.url, None);
        assert!(matches!(
            &plan.local,
            Some(LocalAnswer::File { status: 418, .. })
        ));
        assert_eq!(plan.delay, Duration::from_millis(MAX_DELAY_MS.into()));
        assert!(plan.pause_response && !plan.pause_request);
        let summary = plan.summary().unwrap();
        for part in ["a.json", "X-A set", "Server removed", "60000 ms"] {
            assert!(summary.contains(part), "{summary}");
        }
        assert_eq!(RulePlan::default().summary(), None);
    }

    #[test]
    fn only_credential_values_are_secret() {
        let mut token = rule(
            "",
            "",
            "",
            RuleAction::SetHeader {
                side: MessageSide::Request,
                name: "authorization".into(),
                value: "Bearer x".into(),
            },
        );
        assert_eq!(token.secret_mut().map(|value| &**value), Some("Bearer x"));
        assert!(remote("", "http://b.test").secret_mut().is_none());
    }

    #[test]
    fn a_rule_is_stored_by_its_kind() {
        let kept = rule("a.test", "", "GET", RuleAction::Delay { ms: 5 });
        let json = serde_json::to_string(&kept).unwrap();
        assert_eq!(
            json,
            r#"{"id":"r","calls":{"hosts":"a.test","method":"GET"},"action":{"kind":"delay","ms":5}}"#
        );
        let read: ProxyRule = serde_json::from_str(&json).unwrap();
        assert_eq!(
            ProxyRule {
                enabled: true,
                ..read
            },
            kept
        );
    }
}
