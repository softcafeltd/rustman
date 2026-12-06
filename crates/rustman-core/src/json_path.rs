use std::fmt;

use serde_json::Value;

pub const MAX_SELECTED: usize = 10_000;

const MAX_DEPTH: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathError {
    pub offset: usize,
    pub message: String,
}

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at {}", self.message, self.offset)
    }
}

impl std::error::Error for PathError {}

#[derive(Debug, Clone, PartialEq)]
enum Selector {
    Name(String),
    Index(i64),
    Wildcard,
    Slice(Option<i64>, Option<i64>),
    Filter(Filter),
}

#[derive(Debug, Clone, PartialEq)]
struct Segment {
    descend: bool,
    selector: Selector,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Debug, Clone, PartialEq)]
struct Filter {
    operand: Vec<Selector>,
    test: Option<(Op, Value)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct JsonPath(Vec<Segment>);

#[derive(Debug, Clone, PartialEq)]
pub struct Selected<'a> {
    pub path: String,
    pub value: &'a Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Selection<'a> {
    pub items: Vec<Selected<'a>>,
    pub truncated: bool,
}

struct Parser<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += c.len_utf8();
        Some(c)
    }

    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.pos += c.len_utf8();
            true
        } else {
            false
        }
    }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.bump();
        }
    }

    fn error<T>(&self, message: impl Into<String>) -> Result<T, PathError> {
        Err(PathError {
            offset: self.pos,
            message: message.into(),
        })
    }

    fn expect(&mut self, c: char) -> Result<(), PathError> {
        if self.eat(c) {
            Ok(())
        } else {
            self.error(format!("expected '{c}'"))
        }
    }

    fn segments(&mut self) -> Result<Vec<Segment>, PathError> {
        let mut segments = Vec::new();
        while self.peek().is_some() {
            let descend = self.src[self.pos..].starts_with("..");
            if descend {
                self.pos += 2;
            } else if self.eat('.') {
            } else if self.peek() != Some('[') {
                return self.error(format!("unexpected '{}'", self.peek().unwrap_or(' ')));
            }
            let selector = if self.peek() == Some('[') {
                self.bracket()?
            } else if self.eat('*') {
                Selector::Wildcard
            } else {
                Selector::Name(self.dot_name()?)
            };
            segments.push(Segment { descend, selector });
        }
        Ok(segments)
    }

    fn dot_name(&mut self) -> Result<String, PathError> {
        let start = self.pos;
        while let Some(c) = self.peek() {
            if matches!(c, '.' | '[') {
                break;
            }
            self.bump();
        }
        if self.pos == start {
            return self.error("expected a name");
        }
        Ok(self.src[start..self.pos].to_owned())
    }

    fn bracket(&mut self) -> Result<Selector, PathError> {
        self.expect('[')?;
        self.skip_ws();
        let selector = match self.peek() {
            Some('*') => {
                self.bump();
                Selector::Wildcard
            }
            Some(quote @ ('\'' | '"')) => Selector::Name(self.quoted(quote)?),
            Some('?') => {
                self.bump();
                Selector::Filter(self.filter()?)
            }
            Some(c) if c == '-' || c == ':' || c.is_ascii_digit() => self.index_or_slice()?,
            Some(_) => return self.error("expected an index, a name or '*'"),
            None => return self.error("unterminated '['"),
        };
        self.skip_ws();
        self.expect(']')?;
        Ok(selector)
    }

    fn quoted(&mut self, quote: char) -> Result<String, PathError> {
        self.expect(quote)?;
        let mut out = String::new();
        loop {
            match self.bump() {
                None => return self.error("unterminated string"),
                Some(c) if c == quote => return Ok(out),
                Some('\\') => match self.bump() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some(c) => out.push(c),
                    None => return self.error("unterminated string"),
                },
                Some(c) => out.push(c),
            }
        }
    }

    fn integer(&mut self) -> Result<Option<i64>, PathError> {
        let start = self.pos;
        self.eat('-');
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.bump();
        }
        let text = &self.src[start..self.pos];
        if text.is_empty() {
            return Ok(None);
        }
        match text.parse() {
            Ok(n) => Ok(Some(n)),
            Err(_) => {
                self.pos = start;
                self.error("not a valid index")
            }
        }
    }

    fn index_or_slice(&mut self) -> Result<Selector, PathError> {
        let first = self.integer()?;
        self.skip_ws();
        if self.eat(':') {
            self.skip_ws();
            let second = self.integer()?;
            return Ok(Selector::Slice(first, second));
        }
        match first {
            Some(n) => Ok(Selector::Index(n)),
            None => self.error("expected an index"),
        }
    }

    fn filter(&mut self) -> Result<Filter, PathError> {
        self.skip_ws();
        self.expect('(')?;
        self.skip_ws();
        self.expect('@')?;
        let mut operand = Vec::new();
        loop {
            match self.peek() {
                Some('.') => {
                    self.bump();
                    operand.push(Selector::Name(self.filter_name()?));
                }
                Some('[') => match self.bracket()? {
                    selector @ (Selector::Name(_) | Selector::Index(_)) => operand.push(selector),
                    _ => return self.error("a filter can only follow keys and indexes"),
                },
                _ => break,
            }
        }
        self.skip_ws();
        let test = match self.peek() {
            Some(')') => None,
            _ => {
                let op = self.operator()?;
                self.skip_ws();
                Some((op, self.literal()?))
            }
        };
        self.skip_ws();
        self.expect(')')?;
        Ok(Filter { operand, test })
    }

    fn filter_name(&mut self) -> Result<String, PathError> {
        let start = self.pos;
        while let Some(c) = self.peek() {
            if c.is_whitespace() || matches!(c, '.' | '[' | ')' | '=' | '!' | '<' | '>') {
                break;
            }
            self.bump();
        }
        if self.pos == start {
            return self.error("expected a name");
        }
        Ok(self.src[start..self.pos].to_owned())
    }

    fn operator(&mut self) -> Result<Op, PathError> {
        let rest = &self.src[self.pos..];
        let (op, len) = if rest.starts_with("==") {
            (Op::Eq, 2)
        } else if rest.starts_with("!=") {
            (Op::Ne, 2)
        } else if rest.starts_with("<=") {
            (Op::Le, 2)
        } else if rest.starts_with(">=") {
            (Op::Ge, 2)
        } else if rest.starts_with('<') {
            (Op::Lt, 1)
        } else if rest.starts_with('>') {
            (Op::Gt, 1)
        } else {
            return self.error("expected a comparison like ==, !=, <, <=, > or >=");
        };
        self.pos += len;
        Ok(op)
    }

    fn literal(&mut self) -> Result<Value, PathError> {
        match self.peek() {
            Some(quote @ ('\'' | '"')) => Ok(Value::String(self.quoted(quote)?)),
            Some(c) if c == '-' || c == '+' || c.is_ascii_digit() => {
                let start = self.pos;
                while self
                    .peek()
                    .is_some_and(|c| c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | 'e' | 'E'))
                {
                    self.bump();
                }
                let number = self.src[start..self.pos]
                    .parse::<f64>()
                    .ok()
                    .and_then(serde_json::Number::from_f64);
                match number {
                    Some(n) => Ok(Value::Number(n)),
                    None => {
                        self.pos = start;
                        self.error("not a valid number")
                    }
                }
            }
            Some(c) if c.is_ascii_alphabetic() => {
                let start = self.pos;
                while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
                    self.bump();
                }
                match &self.src[start..self.pos] {
                    "true" => Ok(Value::Bool(true)),
                    "false" => Ok(Value::Bool(false)),
                    "null" => Ok(Value::Null),
                    _ => {
                        self.pos = start;
                        self.error("expected a number, a quoted string, true, false or null")
                    }
                }
            }
            _ => self.error("expected a value to compare with"),
        }
    }
}

impl JsonPath {
    pub fn parse(text: &str) -> Result<Self, PathError> {
        let text = text.trim();
        let mut parser = Parser { src: text, pos: 0 };
        if !parser.eat('$') {
            return parser.error("a path starts with '$'");
        }
        Ok(Self(parser.segments()?))
    }

    pub fn js_accessor(&self) -> Option<String> {
        let mut out = String::new();
        for segment in &self.0 {
            if segment.descend {
                return None;
            }
            match &segment.selector {
                Selector::Name(name) => {
                    out.push('[');
                    out.push_str(&serde_json::to_string(name).ok()?);
                    out.push(']');
                }
                Selector::Index(index) if *index >= 0 => out.push_str(&format!("[{index}]")),
                _ => return None,
            }
        }
        Some(out)
    }

    pub fn replace_all(&self, root: &mut Value, with: &Value) -> usize {
        let paths: Vec<String> = self
            .select(root)
            .items
            .into_iter()
            .map(|item| item.path)
            .collect();
        let mut replaced = 0;
        for path in paths {
            if path == "$" {
                *root = with.clone();
                replaced += 1;
                continue;
            }
            let Ok(exact) = Self::parse(&path) else {
                continue;
            };
            if let Some(slot) = exact.slot(root) {
                *slot = with.clone();
                replaced += 1;
            }
        }
        replaced
    }

    fn slot<'a>(&self, root: &'a mut Value) -> Option<&'a mut Value> {
        let mut current = root;
        for segment in &self.0 {
            current = match (&segment.selector, current) {
                (Selector::Name(name), Value::Object(map)) => map.get_mut(name)?,
                (Selector::Index(index), Value::Array(items)) => {
                    let at = usize::try_from(*index).ok()?;
                    items.get_mut(at)?
                }
                _ => return None,
            };
        }
        Some(current)
    }

    pub fn select<'a>(&self, root: &'a Value) -> Selection<'a> {
        let mut truncated = false;
        let mut nodes = vec![Selected {
            path: "$".to_owned(),
            value: root,
        }];
        for segment in &self.0 {
            let mut next = Vec::new();
            for node in &nodes {
                let mut candidates = vec![node.clone()];
                if segment.descend {
                    candidates = descendants(node);
                }
                for candidate in &candidates {
                    apply(&segment.selector, candidate, &mut next);
                    if next.len() >= MAX_SELECTED {
                        next.truncate(MAX_SELECTED);
                        truncated = true;
                        break;
                    }
                }
                if truncated {
                    break;
                }
            }
            nodes = next;
            if nodes.is_empty() {
                break;
            }
        }
        Selection {
            items: nodes,
            truncated,
        }
    }
}

fn descendants<'a>(start: &Selected<'a>) -> Vec<Selected<'a>> {
    let mut out = Vec::new();
    let mut stack = vec![(start.clone(), 0_usize)];
    while let Some((node, depth)) = stack.pop() {
        if out.len() >= MAX_SELECTED * 4 {
            break;
        }
        if depth < MAX_DEPTH {
            let mut children = children_of(&node);
            children.reverse();
            stack.extend(children.into_iter().map(|c| (c, depth + 1)));
        }
        out.push(node);
    }
    out
}

fn children_of<'a>(node: &Selected<'a>) -> Vec<Selected<'a>> {
    match node.value {
        Value::Object(map) => map
            .iter()
            .map(|(key, value)| Selected {
                path: child_path(&node.path, key),
                value,
            })
            .collect(),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .map(|(i, value)| Selected {
                path: format!("{}[{i}]", node.path),
                value,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn child_path(parent: &str, key: &str) -> String {
    let plain = !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
        && !key.starts_with(|c: char| c.is_ascii_digit());
    if plain {
        format!("{parent}.{key}")
    } else {
        let escaped = key.replace('\\', "\\\\").replace('\'', "\\'");
        format!("{parent}['{escaped}']")
    }
}

fn resolve_index(len: usize, index: i64) -> Option<usize> {
    let len = i64::try_from(len).ok()?;
    let at = if index < 0 { len + index } else { index };
    (0..len).contains(&at).then(|| usize::try_from(at).ok())?
}

fn apply<'a>(selector: &Selector, node: &Selected<'a>, out: &mut Vec<Selected<'a>>) {
    match selector {
        Selector::Name(name) => {
            if let Value::Object(map) = node.value
                && let Some(value) = map.get(name)
            {
                out.push(Selected {
                    path: child_path(&node.path, name),
                    value,
                });
            }
        }
        Selector::Index(index) => {
            if let Value::Array(items) = node.value
                && let Some(i) = resolve_index(items.len(), *index)
            {
                out.push(Selected {
                    path: format!("{}[{i}]", node.path),
                    value: &items[i],
                });
            }
        }
        Selector::Wildcard => out.extend(children_of(node)),
        Selector::Slice(from, to) => {
            if let Value::Array(items) = node.value {
                let len = i64::try_from(items.len()).unwrap_or(i64::MAX);
                let clamp = |bound: i64| {
                    let bound = if bound < 0 { len + bound } else { bound };
                    usize::try_from(bound.clamp(0, len)).unwrap_or(0)
                };
                let start = from.map_or(0, clamp);
                let end = to.map_or(items.len(), clamp);
                for (i, value) in items.iter().enumerate().take(end).skip(start) {
                    out.push(Selected {
                        path: format!("{}[{i}]", node.path),
                        value,
                    });
                }
            }
        }
        Selector::Filter(filter) => {
            for child in children_of(node) {
                if filter.matches(child.value) {
                    out.push(child);
                }
            }
        }
    }
}

impl Filter {
    fn matches(&self, value: &Value) -> bool {
        let mut current = Some(value);
        for selector in &self.operand {
            current = current.and_then(|v| match (selector, v) {
                (Selector::Name(name), Value::Object(map)) => map.get(name),
                (Selector::Index(i), Value::Array(items)) => {
                    resolve_index(items.len(), *i).map(|i| &items[i])
                }
                _ => None,
            });
        }
        match &self.test {
            None => current.is_some(),
            Some((op, literal)) => compare(*op, current, literal),
        }
    }
}

fn compare(op: Op, left: Option<&Value>, right: &Value) -> bool {
    let Some(left) = left else {
        return op == Op::Ne;
    };
    let ordering = match (left, right) {
        (Value::Number(a), Value::Number(b)) => a.as_f64().partial_cmp(&b.as_f64()),
        (Value::String(a), Value::String(b)) => Some(a.cmp(b)),
        _ => None,
    };
    match op {
        Op::Eq => left == right || ordering == Some(std::cmp::Ordering::Equal),
        Op::Ne => !(left == right || ordering == Some(std::cmp::Ordering::Equal)),
        Op::Lt => ordering.is_some_and(std::cmp::Ordering::is_lt),
        Op::Le => ordering.is_some_and(std::cmp::Ordering::is_le),
        Op::Gt => ordering.is_some_and(std::cmp::Ordering::is_gt),
        Op::Ge => ordering.is_some_and(std::cmp::Ordering::is_ge),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilterError {
    NotJson,
    BadPath(PathError),
}

impl fmt::Display for FilterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotJson => f.write_str("Not JSON"),
            Self::BadPath(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for FilterError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filtered {
    pub text: String,
    pub count: usize,
    pub truncated: bool,
    pub only_path: Option<String>,
    pub only_value: Option<String>,
}

pub fn filter_body(body: &str, query: &str) -> Result<Filtered, FilterError> {
    let path = JsonPath::parse(query).map_err(FilterError::BadPath)?;
    let root: Value = serde_json::from_str(body).map_err(|_| FilterError::NotJson)?;
    let selection = path.select(&root);
    let count = selection.items.len();
    let text = match selection.items.as_slice() {
        [] => String::new(),
        [one] => pretty(one.value),
        many => pretty(&Value::Array(
            many.iter().map(|s| s.value.clone()).collect(),
        )),
    };
    Ok(Filtered {
        text,
        count,
        truncated: selection.truncated,
        only_path: match selection.items.as_slice() {
            [one] => Some(one.path.clone()),
            _ => None,
        },
        only_value: match selection.items.as_slice() {
            [one] => Some(match one.value {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            }),
            _ => None,
        },
    })
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn sample() -> Value {
        json!({
            "store": {
                "book": [
                    {"title": "A", "price": 8.5, "tags": ["x"], "isbn": "1"},
                    {"title": "B", "price": 12, "tags": []},
                    {"title": "C", "price": 22.0, "available": true}
                ],
                "name": "shop",
                "a b": 1
            },
            "n": null
        })
    }

    fn values(path: &str) -> Vec<Value> {
        let root = sample();
        let path = JsonPath::parse(path).expect("parse");
        path.select(&root)
            .items
            .into_iter()
            .map(|s| s.value.clone())
            .collect()
    }

    fn paths(path: &str) -> Vec<String> {
        let root = sample();
        let path = JsonPath::parse(path).expect("parse");
        path.select(&root)
            .items
            .into_iter()
            .map(|s| s.path)
            .collect()
    }

    #[test]
    fn root_and_names() {
        assert_eq!(values("$"), vec![sample()]);
        assert_eq!(values("$.store.name"), vec![json!("shop")]);
        assert_eq!(values("$['store']['a b']"), vec![json!(1)]);
        assert_eq!(values("$[\"store\"].name"), vec![json!("shop")]);
        assert!(values("$.missing").is_empty());
        assert!(values("$.store.name.deeper").is_empty());
    }

    #[test]
    fn indexes_and_slices() {
        assert_eq!(values("$.store.book[0].title"), vec![json!("A")]);
        assert_eq!(values("$.store.book[-1].title"), vec![json!("C")]);
        assert!(values("$.store.book[3]").is_empty());
        assert!(values("$.store.book[-4]").is_empty());
        let titles = |p: &str| -> Vec<Value> { values(p) };
        assert_eq!(
            titles("$.store.book[0:2].title"),
            vec![json!("A"), json!("B")]
        );
        assert_eq!(
            titles("$.store.book[1:].title"),
            vec![json!("B"), json!("C")]
        );
        assert_eq!(titles("$.store.book[:1].title"), vec![json!("A")]);
        assert_eq!(
            titles("$.store.book[-2:].title"),
            vec![json!("B"), json!("C")]
        );
        assert!(titles("$.store.book[2:1].title").is_empty());
        assert_eq!(titles("$.store.book[0:99].title").len(), 3);
    }

    #[test]
    fn wildcards() {
        assert_eq!(values("$.store.book[*].title").len(), 3);
        assert_eq!(values("$.store.*").len(), 3);
        assert_eq!(values("$.n.*").len(), 0);
    }

    #[test]
    fn recursive_descent() {
        assert_eq!(values("$..title"), vec![json!("A"), json!("B"), json!("C")]);
        assert_eq!(values("$..tags[0]"), vec![json!("x")]);
        assert_eq!(values("$..price").len(), 3);
        assert_eq!(values("$..[0].title"), vec![json!("A")]);
    }

    #[test]
    fn filters_compare_numbers_strings_booleans_and_null() {
        assert_eq!(
            values("$.store.book[?(@.price > 10)].title"),
            vec![json!("B"), json!("C")]
        );
        assert_eq!(
            values("$.store.book[?(@.price <= 12)].title"),
            vec![json!("A"), json!("B")]
        );
        assert_eq!(
            values("$.store.book[?(@.title == 'B')].price"),
            vec![json!(12)]
        );
        assert_eq!(
            values("$.store.book[?(@.title != \"B\")].title"),
            vec![json!("A"), json!("C")]
        );
        assert_eq!(
            values("$.store.book[?(@.available == true)].title"),
            vec![json!("C")]
        );
        assert_eq!(values("$[?(@ == null)]"), vec![Value::Null]);
        assert_eq!(
            values("$.store.book[?(@.price == 22)].title"),
            vec![json!("C")]
        );
        assert_eq!(values("$.store.book[?(@.price >= 12.0)].title").len(), 2);
        assert_eq!(
            values("$.store.book[?(@.price < 9)].title"),
            vec![json!("A")]
        );
    }

    #[test]
    fn filter_existence_and_missing_keys() {
        assert_eq!(values("$.store.book[?(@.isbn)].title"), vec![json!("A")]);
        assert_eq!(values("$.store.book[?(@.isbn != '1')].title").len(), 2);
        assert!(values("$.store.book[?(@.isbn > 0)].title").is_empty());
        assert_eq!(
            values("$.store.book[?(@.tags[0] == 'x')].title"),
            vec![json!("A")]
        );
        assert_eq!(
            values("$.store.book[?(@['title'] == 'A')].title"),
            vec![json!("A")]
        );
    }

    #[test]
    fn mixed_types_never_order() {
        assert!(values("$.store.book[?(@.title > 3)]").is_empty());
        assert!(values("$.store.book[?(@.price > 'a')]").is_empty());
    }

    #[test]
    fn normalised_paths() {
        assert_eq!(paths("$.store['a b']"), vec!["$.store['a b']".to_owned()]);
        assert_eq!(
            paths("$..title"),
            vec![
                "$.store.book[0].title".to_owned(),
                "$.store.book[1].title".to_owned(),
                "$.store.book[2].title".to_owned()
            ]
        );
    }

    #[test]
    fn parse_errors_name_the_offset() {
        let error = |p: &str| JsonPath::parse(p).unwrap_err();
        assert_eq!(error("store").offset, 0);
        assert!(error("$.").message.contains("name"));
        assert!(error("$[").message.contains("unterminated"));
        assert!(error("$[abc]").message.contains("expected"));
        assert!(error("$['x").message.contains("unterminated string"));
        assert!(error("$[?(@.a ?? 1)]").message.contains("comparison"));
        assert!(error("$[?(@.a == )]").message.contains("value"));
        assert!(
            error("$[?(@.a == foo)]")
                .message
                .contains("expected a number")
        );
        assert!(error("$[?(@.a == 1]").message.contains("expected ')'"));
        assert!(error("$[99999999999999999999]").message.contains("index"));
        assert!(error("$x").message.contains("unexpected"));
        assert_eq!(error("$.a[").offset, 4);
    }

    #[test]
    fn surrounding_whitespace_is_ignored() {
        assert!(JsonPath::parse("  $.a \n").is_ok());
    }

    #[test]
    fn unicode_names_work() {
        let root = json!({"héllo": {"日本": 1}});
        let path = JsonPath::parse("$.héllo.日本").unwrap();
        assert_eq!(path.select(&root).items[0].value, &json!(1));
    }

    #[test]
    fn selection_is_capped() {
        let root = Value::Array((0..MAX_SELECTED + 50).map(Value::from).collect());
        let selection = JsonPath::parse("$[*]").unwrap().select(&root);
        assert_eq!(selection.items.len(), MAX_SELECTED);
        assert!(selection.truncated);
    }

    #[test]
    fn deep_documents_do_not_overflow() {
        let mut text = String::new();
        for _ in 0..120 {
            text.push_str("{\"a\":");
        }
        text.push('1');
        for _ in 0..120 {
            text.push('}');
        }
        let root: Value = serde_json::from_str(&text).unwrap();
        let selection = JsonPath::parse("$..a").unwrap().select(&root);
        assert_eq!(selection.items.len(), 120);
    }

    #[test]
    fn filter_body_renders_one_many_and_none() {
        let body = serde_json::to_string(&sample()).unwrap();
        let one = filter_body(&body, "$.store.name").unwrap();
        assert_eq!(one.text, "\"shop\"");
        assert_eq!(one.count, 1);
        assert_eq!(one.only_path.as_deref(), Some("$.store.name"));
        let many = filter_body(&body, "$..title").unwrap();
        assert_eq!(many.count, 3);
        assert!(many.text.starts_with('['));
        assert_eq!(many.only_path, None);
        let none = filter_body(&body, "$.nope").unwrap();
        assert_eq!(none.count, 0);
        assert!(none.text.is_empty());
        let null = filter_body(&body, "$.n").unwrap();
        assert_eq!(null.text, "null");
        assert_eq!(null.count, 1);
    }

    #[test]
    fn filter_body_reports_not_json_and_bad_path() {
        assert_eq!(filter_body("<html>", "$.a"), Err(FilterError::NotJson));
        assert!(matches!(
            filter_body("{}", "a"),
            Err(FilterError::BadPath(_))
        ));
        assert_eq!(FilterError::NotJson.to_string(), "Not JSON");
    }
}
