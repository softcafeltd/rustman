use std::cmp::Reverse;

use super::MockOptions;
use crate::domain::collection::SavedRequest;
use crate::example::SavedExample;
use crate::url::{decode_path_segment, path_of};

const SUGGESTIONS: usize = 5;

/// A call to the mock.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Incoming {
    pub method: String,
    /// The path as sent, without the query.
    pub path: String,
    /// Decoded, in order.
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Incoming {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Segment {
    Literal(String),
    /// A segment holding one variable: `{{id}}`, `:id`, `{id}` or
    /// `order-{{id}}`.
    Variable {
        before: String,
        name: String,
        after: String,
    },
}

impl Segment {
    fn parse(text: &str) -> Self {
        let variable = |before: &str, name: &str, after: &str| Self::Variable {
            before: decode_path_segment(before),
            name: name.trim().trim_start_matches('$').to_owned(),
            after: decode_path_segment(after),
        };
        if let Some((before, rest)) = text.split_once("{{")
            && let Some((name, after)) = rest.split_once("}}")
        {
            // A second variable in the segment is matched by the first.
            return match after.rsplit_once("}}") {
                Some((_, last)) => variable(before, name, last),
                None => variable(before, name, after),
            };
        }
        if let Some(name) = text.strip_prefix(':').filter(|name| !name.is_empty()) {
            return variable("", name, "");
        }
        if let Some((before, rest)) = text.split_once('{')
            && let Some((name, after)) = rest.split_once('}')
        {
            return variable(before, name, after);
        }
        Self::Literal(decode_path_segment(text))
    }

    fn matches(&self, segment: &str) -> bool {
        match self {
            Self::Literal(literal) => literal == segment,
            Self::Variable { .. } => self.capture(segment).is_some(),
        }
    }

    fn capture<'a>(&'a self, segment: &'a str) -> Option<(&'a str, &'a str)> {
        let Self::Variable {
            before,
            name,
            after,
        } = self
        else {
            return None;
        };
        let value = segment.strip_prefix(before.as_str())?;
        let value = value.strip_suffix(after.as_str())?;
        (!value.is_empty()).then_some((name.as_str(), value))
    }

    fn is_literal(&self) -> bool {
        matches!(self, Self::Literal(_))
    }

    /// Whether part of the segment is fixed, as in `order-{{id}}`.
    fn is_partly_literal(&self) -> bool {
        matches!(self, Self::Variable { before, after, .. }
            if !before.is_empty() || !after.is_empty())
    }
}

/// One request of the collection as something to call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub request_id: String,
    pub name: String,
    pub method: String,
    /// The path as written in the request, base path included.
    pub path: String,
    pub examples: Vec<SavedExample>,
    segments: Vec<Segment>,
    params: Vec<(String, String)>,
    headers: Vec<(String, String)>,
}

impl Route {
    fn new(request: &SavedRequest, options: &MockOptions) -> Self {
        let path = join(&options.base_path, path_of(&request.url));
        let matchers = options.matchers.get(&request.id);
        let wanted = |names: Option<&Vec<String>>, rows: &[crate::domain::request::KeyValue]| {
            rows.iter()
                .filter(|row| row.enabled)
                .filter(|row| {
                    names.is_some_and(|names| {
                        names
                            .iter()
                            .any(|name| name.eq_ignore_ascii_case(row.key.trim()))
                    })
                })
                .map(|row| (row.key.trim().to_owned(), row.value.trim().to_owned()))
                .collect()
        };
        Self {
            request_id: request.id.clone(),
            name: request.name.clone(),
            method: request.method.as_str().to_owned(),
            segments: segments(&path).map(Segment::parse).collect(),
            path,
            examples: request.examples.clone(),
            params: wanted(matchers.map(|m| &m.params), &request.params),
            headers: wanted(matchers.map(|m| &m.headers), &request.headers),
        }
    }

    fn matches_path(&self, segments: &[String]) -> bool {
        self.segments.len() == segments.len()
            && self
                .segments
                .iter()
                .zip(segments)
                .all(|(template, segment)| template.matches(segment))
    }

    fn matches_values(&self, call: &Incoming) -> bool {
        self.params.iter().all(|(name, wanted)| {
            call.query
                .iter()
                .any(|(key, value)| key == name && value_matches(wanted, value))
        }) && self.headers.iter().all(|(name, wanted)| {
            call.header(name)
                .is_some_and(|value| value_matches(wanted, value))
        })
    }

    /// Most fixed text first, then the most params and headers asked for.
    fn specificity(&self) -> (usize, usize, usize) {
        let count = |test: fn(&Segment) -> bool| self.segments.iter().filter(|s| test(s)).count();
        (
            count(Segment::is_literal),
            count(Segment::is_partly_literal),
            self.params.len() + self.headers.len(),
        )
    }
}

/// A value that is a `{{variable}}` asks for the name alone.
fn value_matches(wanted: &str, value: &str) -> bool {
    wanted.contains("{{") || wanted == value.trim()
}

fn join(base: &str, path: &str) -> String {
    let base = base.trim().trim_matches('/');
    let path = path.trim_start_matches('/');
    if base.is_empty() {
        format!("/{path}")
    } else {
        format!("/{base}/{path}")
    }
}

fn segments(path: &str) -> impl Iterator<Item = &str> {
    path.trim_matches('/')
        .split('/')
        .filter(|segment| !segment.is_empty())
}

/// Every request of a collection that can be called.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RouteTable {
    routes: Vec<Route>,
}

/// Where a call goes.
#[derive(Debug, PartialEq, Eq)]
pub enum Routed<'a> {
    To {
        route: &'a Route,
        /// The path's variables with the values the call gave them.
        path: Vec<(String, String)>,
    },
    /// Nothing matches; the closest routes, best first.
    Nowhere { nearest: Vec<&'a Route> },
}

impl RouteTable {
    /// The routes of `requests`, which come in the order shown in the tree.
    /// Requests without a URL and WebSocket ones are left out.
    pub fn new<'a>(
        requests: impl IntoIterator<Item = &'a SavedRequest>,
        options: &MockOptions,
    ) -> Self {
        let callable = |request: &&SavedRequest| {
            let url = request.url.trim().to_ascii_lowercase();
            !url.is_empty() && !url.starts_with("ws://") && !url.starts_with("wss://")
        };
        Self {
            routes: requests
                .into_iter()
                .filter(callable)
                .map(|request| Route::new(request, options))
                .collect(),
        }
    }

    pub fn routes(&self) -> &[Route] {
        &self.routes
    }

    /// The route for `call`: the most specific match, the first declared of
    /// equals. `HEAD` falls back to the `GET` route.
    pub fn route(&self, call: &Incoming) -> Routed<'_> {
        let path: Vec<String> = segments(&call.path).map(decode_path_segment).collect();
        let best = |method: &str| {
            self.routes
                .iter()
                .enumerate()
                .filter(|(_, route)| {
                    route.method.eq_ignore_ascii_case(method)
                        && route.matches_path(&path)
                        && route.matches_values(call)
                })
                .max_by_key(|(index, route)| (route.specificity(), Reverse(*index)))
                .map(|(_, route)| route)
        };
        let is_head = call.method.eq_ignore_ascii_case("HEAD");
        let found = best(&call.method).or_else(|| is_head.then(|| best("GET")).flatten());
        match found {
            Some(route) => Routed::To {
                route,
                path: route
                    .segments
                    .iter()
                    .zip(&path)
                    .filter_map(|(template, segment)| template.capture(segment))
                    .map(|(name, value)| (name.to_owned(), value.to_owned()))
                    .collect(),
            },
            None => Routed::Nowhere {
                nearest: self.nearest(&call.method, &path),
            },
        }
    }

    fn nearest(&self, method: &str, path: &[String]) -> Vec<&Route> {
        let mut scored: Vec<_> = self
            .routes
            .iter()
            .map(|route| {
                let shared = route
                    .segments
                    .iter()
                    .zip(path)
                    .filter(|(template, segment)| template.matches(segment))
                    .count();
                let missing = route.segments.len().abs_diff(path.len());
                let same_method = route.method.eq_ignore_ascii_case(method);
                (
                    Reverse(route.matches_path(path)),
                    Reverse(shared),
                    missing,
                    !same_method,
                    route,
                )
            })
            .collect();
        scored.sort_by_key(|(whole, shared, missing, other_method, _)| {
            (*whole, *shared, *missing, *other_method)
        });
        scored
            .into_iter()
            .take(SUGGESTIONS)
            .map(|(.., route)| route)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::Matchers;
    use super::*;
    use crate::domain::request::{HttpMethod, KeyValue};

    fn request(id: &str, method: HttpMethod, url: &str) -> SavedRequest {
        let mut request = SavedRequest::new_in("c".into(), id.to_uppercase());
        request.id = id.into();
        request.method = method;
        request.url = url.into();
        request
    }

    fn table(requests: &[(&str, &str)]) -> RouteTable {
        let requests: Vec<_> = requests
            .iter()
            .map(|(id, url)| request(id, HttpMethod::Get, url))
            .collect();
        RouteTable::new(&requests, &MockOptions::default())
    }

    fn get(path: &str) -> Incoming {
        Incoming {
            method: "GET".into(),
            path: path.into(),
            ..Incoming::default()
        }
    }

    fn matched(table: &RouteTable, call: &Incoming) -> Option<String> {
        match table.route(call) {
            Routed::To { route, .. } => Some(route.request_id.clone()),
            Routed::Nowhere { .. } => None,
        }
    }

    #[test]
    fn every_way_to_write_a_path_variable_matches_one_segment() {
        let table = table(&[
            ("a", "{{base}}/users/{{id}}"),
            ("b", "https://api.test/orders/:order?x=1"),
            ("c", "api.test/items/{item}/parts"),
            ("d", "{{base}}/files/report-{{day}}.csv"),
        ]);
        for (path, id) in [
            ("/users/7", "a"),
            ("/users/7/", "a"),
            ("/orders/a%20b", "b"),
            ("/items/x/parts", "c"),
            ("/files/report-monday.csv", "d"),
        ] {
            assert_eq!(matched(&table, &get(path)).as_deref(), Some(id), "{path}");
        }
        for path in ["/users", "/users/7/x", "/files/report-.csv", "/"] {
            assert_eq!(matched(&table, &get(path)), None, "{path}");
        }
        let Routed::To { path, .. } = table.route(&get("/orders/a%20b")) else {
            panic!("matches")
        };
        assert_eq!(path, [("order".to_owned(), "a b".to_owned())]);
    }

    #[test]
    fn the_most_literal_route_wins_then_the_first_declared() {
        let table = table(&[
            ("any", "{{base}}/users/{{id}}"),
            ("part", "{{base}}/users/u-{{id}}"),
            ("me", "{{base}}/users/me"),
            ("again", "{{base}}/users/:id"),
        ]);
        assert_eq!(matched(&table, &get("/users/me")).as_deref(), Some("me"));
        assert_eq!(matched(&table, &get("/users/u-1")).as_deref(), Some("part"));
        assert_eq!(matched(&table, &get("/users/1")).as_deref(), Some("any"));
    }

    #[test]
    fn marked_params_and_headers_pick_between_requests_of_one_path() {
        let row = |key: &str, value: &str| KeyValue {
            key: key.into(),
            value: value.into(),
            ..KeyValue::new_empty()
        };
        let plain = request("plain", HttpMethod::Get, "{{base}}/search");
        let mut paged = request("paged", HttpMethod::Get, "{{base}}/search?page=2");
        paged.params = vec![row("page", "2")];
        let mut tenant = request("tenant", HttpMethod::Get, "{{base}}/search");
        tenant.headers = vec![row("X-Tenant", "{{tenant}}")];
        let options = MockOptions {
            matchers: [
                (
                    "paged".to_owned(),
                    Matchers {
                        params: vec!["page".into()],
                        ..Matchers::default()
                    },
                ),
                (
                    "tenant".to_owned(),
                    Matchers {
                        headers: vec!["x-tenant".into()],
                        ..Matchers::default()
                    },
                ),
            ]
            .into(),
            ..MockOptions::default()
        };
        let table = RouteTable::new(&[plain, paged, tenant], &options);
        let mut call = get("/search");
        assert_eq!(matched(&table, &call).as_deref(), Some("plain"));
        call.query = vec![("page".into(), "3".into())];
        assert_eq!(matched(&table, &call).as_deref(), Some("plain"));
        call.query = vec![("page".into(), "2".into())];
        assert_eq!(matched(&table, &call).as_deref(), Some("paged"));
        call.query.clear();
        call.headers = vec![("x-tenant".into(), "acme".into())];
        assert_eq!(matched(&table, &call).as_deref(), Some("tenant"));
    }

    #[test]
    fn the_base_path_is_put_before_every_route() {
        let options = MockOptions {
            base_path: "v1/".into(),
            ..MockOptions::default()
        };
        let table = RouteTable::new(&[request("a", HttpMethod::Get, "{{base}}/users")], &options);
        assert_eq!(table.routes()[0].path, "/v1/users");
        assert!(matched(&table, &get("/v1/users")).is_some());
        assert!(matched(&table, &get("/users")).is_none());
    }

    #[test]
    fn head_uses_the_get_route_and_a_miss_names_the_nearest() {
        let table = RouteTable::new(
            &[
                request("list", HttpMethod::Get, "{{base}}/users"),
                request("other", HttpMethod::Get, "{{base}}/orders/x/y"),
                request("add", HttpMethod::Post, "{{base}}/users/{{id}}"),
                request("socket", HttpMethod::Get, "ws://api.test/live"),
            ],
            &MockOptions::default(),
        );
        assert_eq!(table.routes().len(), 3, "a WebSocket is not a route");
        let mut call = get("/users");
        call.method = "HEAD".into();
        assert_eq!(matched(&table, &call).as_deref(), Some("list"));

        let Routed::Nowhere { nearest } = table.route(&get("/users/7")) else {
            panic!("GET /users/7 is not declared")
        };
        let ids: Vec<_> = nearest.iter().map(|r| r.request_id.as_str()).collect();
        assert_eq!(ids, ["add", "list", "other"]);
    }
}
