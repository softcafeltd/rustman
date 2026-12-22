//! The proxy's rules as they are edited, and the calls its breakpoints hold.

use iced::widget::text_editor::Content;
use rustman_core::capture::{
    CallMatch, MAX_DELAY_MS, MessageSide, PausedCall, PausedMessage, ProxyRule, RuleAction,
};

/// Longer bodies go on as they are.
const EDITED_BODY: usize = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    Breakpoint,
    MapRemote,
    MapFile,
    MapMock,
    SetHeader,
    RemoveHeader,
    Delay,
}

impl ActionKind {
    pub const ALL: [Self; 7] = [
        Self::Breakpoint,
        Self::MapRemote,
        Self::MapFile,
        Self::MapMock,
        Self::SetHeader,
        Self::RemoveHeader,
        Self::Delay,
    ];
}

impl std::fmt::Display for ActionKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Breakpoint => "Pause to edit",
            Self::MapRemote => "Send to another server",
            Self::MapFile => "Answer from a file",
            Self::MapMock => "Answer from a mock",
            Self::SetHeader => "Set a header",
            Self::RemoveHeader => "Remove a header",
            Self::Delay => "Delay",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleField {
    Method,
    Hosts,
    Path,
    Address,
    File,
    Status,
    HeaderName,
    HeaderValue,
    DelayMs,
}

/// A rule as typed. Fields of the actions not chosen keep their text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleForm {
    /// `None` for a new rule.
    pub id: Option<String>,
    pub kind: ActionKind,
    pub calls: CallMatch,
    pub pauses_request: bool,
    pub pauses_response: bool,
    pub address: String,
    pub file: String,
    pub status: String,
    pub collection_id: Option<String>,
    pub side: MessageSide,
    pub header_name: String,
    pub header_value: String,
    pub delay_ms: String,
    pub problem: Option<String>,
}

impl RuleForm {
    pub fn new(calls: CallMatch) -> Self {
        Self {
            id: None,
            kind: ActionKind::Breakpoint,
            calls,
            pauses_request: true,
            pauses_response: false,
            address: String::new(),
            file: String::new(),
            status: "200".to_owned(),
            collection_id: None,
            side: MessageSide::Request,
            header_name: String::new(),
            header_value: String::new(),
            delay_ms: "1000".to_owned(),
            problem: None,
        }
    }

    pub fn of(rule: &ProxyRule) -> Self {
        let mut form = Self {
            id: Some(rule.id.clone()),
            ..Self::new(rule.calls.clone())
        };
        form.kind = match rule.action.clone() {
            RuleAction::Breakpoint { request, response } => {
                form.pauses_request = request;
                form.pauses_response = response;
                ActionKind::Breakpoint
            }
            RuleAction::MapRemote { to } => {
                form.address = to;
                ActionKind::MapRemote
            }
            RuleAction::MapFile { path, status } => {
                form.file = path;
                form.status = status.to_string();
                ActionKind::MapFile
            }
            RuleAction::MapMock { collection_id } => {
                form.collection_id = Some(collection_id);
                ActionKind::MapMock
            }
            RuleAction::SetHeader { side, name, value } => {
                form.side = side;
                form.header_name = name;
                form.header_value = value;
                ActionKind::SetHeader
            }
            RuleAction::RemoveHeader { side, name } => {
                form.side = side;
                form.header_name = name;
                ActionKind::RemoveHeader
            }
            RuleAction::Delay { ms } => {
                form.delay_ms = ms.to_string();
                ActionKind::Delay
            }
        };
        form
    }

    pub fn field_mut(&mut self, field: RuleField) -> &mut String {
        match field {
            RuleField::Method => &mut self.calls.method,
            RuleField::Hosts => &mut self.calls.hosts,
            RuleField::Path => &mut self.calls.path,
            RuleField::Address => &mut self.address,
            RuleField::File => &mut self.file,
            RuleField::Status => &mut self.status,
            RuleField::HeaderName => &mut self.header_name,
            RuleField::HeaderValue => &mut self.header_value,
            RuleField::DelayMs => &mut self.delay_ms,
        }
    }

    /// What the rule does, or what is missing from it.
    pub fn action(&self) -> Result<RuleAction, String> {
        Ok(match self.kind {
            ActionKind::Breakpoint => {
                if !self.pauses_request && !self.pauses_response {
                    return Err("Choose whether to pause the request, the response, or both".into());
                }
                RuleAction::Breakpoint {
                    request: self.pauses_request,
                    response: self.pauses_response,
                }
            }
            ActionKind::MapRemote => RuleAction::MapRemote {
                to: address(&self.address)?,
            },
            ActionKind::MapFile => {
                if self.file.trim().is_empty() {
                    return Err("Choose the file to answer with".into());
                }
                RuleAction::MapFile {
                    path: self.file.trim().to_owned(),
                    status: status(&self.status)?,
                }
            }
            ActionKind::MapMock => RuleAction::MapMock {
                collection_id: self
                    .collection_id
                    .clone()
                    .ok_or("Choose the collection whose mock answers")?,
            },
            ActionKind::SetHeader => {
                if self.header_value.contains(['\r', '\n']) {
                    return Err("A header's value is one line".into());
                }
                RuleAction::SetHeader {
                    side: self.side,
                    name: header_name(&self.header_name)?,
                    value: self.header_value.clone(),
                }
            }
            ActionKind::RemoveHeader => RuleAction::RemoveHeader {
                side: self.side,
                name: header_name(&self.header_name)?,
            },
            ActionKind::Delay => RuleAction::Delay {
                ms: self
                    .delay_ms
                    .trim()
                    .parse()
                    .ok()
                    .filter(|ms| (1..=MAX_DELAY_MS).contains(ms))
                    .ok_or_else(|| format!("A delay is 1 to {MAX_DELAY_MS} ms"))?,
            },
        })
    }
}

fn status(text: &str) -> Result<u16, String> {
    text.trim()
        .parse()
        .ok()
        .filter(|status| (200..=599).contains(status))
        .ok_or_else(|| "A status is 200 to 599".to_owned())
}

fn header_name(text: &str) -> Result<String, String> {
    let name = text.trim();
    if reqwest::header::HeaderName::from_bytes(name.as_bytes()).is_ok() {
        Ok(name.to_owned())
    } else {
        Err("A header's name has letters, digits and dashes only".to_owned())
    }
}

fn address(text: &str) -> Result<String, String> {
    let to = text.trim();
    let absolute = if to.contains("://") {
        to.to_owned()
    } else {
        format!("http://{to}")
    };
    match reqwest::Url::parse(&absolute) {
        Ok(url) if matches!(url.scheme(), "http" | "https") && url.has_host() => Ok(to.to_owned()),
        _ => Err("Write the server like http://localhost:3000".to_owned()),
    }
}

/// What a rule is for, in one line.
pub fn matched_calls(calls: &CallMatch) -> String {
    let part = |text: &str| Some(text.trim().to_owned()).filter(|text| !text.is_empty());
    let method = part(&calls.method).map(|method| method.to_uppercase());
    let place = match (part(&calls.hosts), part(&calls.path)) {
        (None, None) => None,
        (Some(hosts), None) => Some(hosts),
        (None, Some(path)) => Some(path),
        (Some(hosts), Some(path)) => Some(format!("{hosts} {path}")),
    };
    match (method, place) {
        (None, None) => "Every call".to_owned(),
        (method, place) => [method, place]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" "),
    }
}

/// A call held by a breakpoint, as it is being edited.
#[derive(Debug)]
pub struct PausedForm {
    pub call: PausedCall,
    pub method: String,
    pub url: String,
    pub status: String,
    /// One `Name: value` a line.
    pub headers: Content,
    /// `None` when the body is too long or no text, and goes on as it is.
    pub body: Option<Content>,
    pub problem: Option<String>,
}

impl PausedForm {
    pub fn new(call: PausedCall) -> Self {
        let message = &call.message;
        let headers: Vec<String> = message
            .headers
            .iter()
            .map(|(name, value)| format!("{name}: {value}"))
            .collect();
        let is_encoded = message.headers.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("content-encoding") && !value.eq_ignore_ascii_case("identity")
        });
        let body = std::str::from_utf8(&message.body)
            .ok()
            .filter(|body| !is_encoded && body.len() <= EDITED_BODY)
            .map(Content::with_text);
        Self {
            method: message.method.clone(),
            url: message.url.clone(),
            status: message
                .status
                .map(|status| status.to_string())
                .unwrap_or_default(),
            headers: Content::with_text(&headers.join("\n")),
            body,
            problem: None,
            call,
        }
    }

    /// The message with its edits, or what is wrong with them.
    pub fn edited(&self) -> Result<PausedMessage, String> {
        let before = &self.call.message;
        let status = before.status.map(|_| status(&self.status)).transpose()?;
        if before.status.is_none() {
            reqwest::Method::from_bytes(self.method.trim().as_bytes())
                .map_err(|_| format!("{} is not a method", self.method))?;
            reqwest::Url::parse(self.url.trim())
                .map_err(|e| format!("{} is not a URL: {e}", self.url))?;
        }
        Ok(PausedMessage {
            method: self.method.trim().to_owned(),
            url: self.url.trim().to_owned(),
            status,
            headers: header_lines(&self.headers.text())?,
            body: self.edited_body(),
        })
    }

    /// The editor ends lines its own way, so a body nobody changed is passed
    /// on byte for byte.
    fn edited_body(&self) -> Vec<u8> {
        let before = &self.call.message.body;
        let Some(body) = &self.body else {
            return before.clone();
        };
        let untouched = std::str::from_utf8(before)
            .is_ok_and(|before| Content::<iced::Renderer>::with_text(before).text() == body.text());
        if untouched {
            return before.clone();
        }
        let mut text = body.text();
        if !before.ends_with(b"\n") && text.ends_with('\n') {
            text.pop();
        }
        text.into_bytes()
    }
}

fn header_lines(text: &str) -> Result<Vec<(String, String)>, String> {
    text.lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(index, line)| {
            let (name, value) = line
                .split_once(':')
                .ok_or_else(|| format!("Header line {} isn't \"Name: value\"", index + 1))?;
            Ok((
                header_name(name).map_err(|e| format!("Header line {}: {e}", index + 1))?,
                value.trim().to_owned(),
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use iced::widget::text_editor::{Action, Edit};

    use super::*;

    #[test]
    fn a_form_gives_back_the_rule_it_was_made_of() {
        for action in [
            RuleAction::Breakpoint {
                request: false,
                response: true,
            },
            RuleAction::MapRemote {
                to: "localhost:3000/v2/*".into(),
            },
            RuleAction::MapFile {
                path: "C:/a.json".into(),
                status: 404,
            },
            RuleAction::MapMock {
                collection_id: "c".into(),
            },
            RuleAction::SetHeader {
                side: MessageSide::Response,
                name: "X-A".into(),
                value: "1".into(),
            },
            RuleAction::RemoveHeader {
                side: MessageSide::Request,
                name: "Cookie".into(),
            },
            RuleAction::Delay { ms: 5 },
        ] {
            let rule = ProxyRule {
                id: "r".into(),
                enabled: true,
                calls: CallMatch::default(),
                action: action.clone(),
            };
            assert_eq!(RuleForm::of(&rule).action(), Ok(action));
        }
    }

    #[test]
    fn a_form_says_what_is_missing() {
        let missing = |kind, edit: fn(&mut RuleForm)| {
            let mut form = RuleForm::new(CallMatch::default());
            form.kind = kind;
            edit(&mut form);
            form.action().is_err()
        };
        assert!(missing(ActionKind::Breakpoint, |f| f.pauses_request = false));
        assert!(missing(ActionKind::MapRemote, |f| f.address = "ftp://a".into()));
        assert!(missing(ActionKind::MapRemote, |_| {}));
        assert!(missing(ActionKind::MapFile, |_| {}));
        assert!(missing(ActionKind::MapFile, |f| {
            f.file = "a".into();
            f.status = "99".into();
        }));
        assert!(missing(ActionKind::MapMock, |_| {}));
        assert!(missing(ActionKind::SetHeader, |f| f.header_name = "a b".into()));
        assert!(missing(ActionKind::RemoveHeader, |_| {}));
        assert!(missing(ActionKind::Delay, |f| f.delay_ms = "60001".into()));
    }

    #[test]
    fn a_rule_says_which_calls_it_is_for() {
        let said = |method: &str, hosts: &str, path: &str| {
            matched_calls(&CallMatch {
                hosts: hosts.into(),
                path: path.into(),
                method: method.into(),
            })
        };
        assert_eq!(said("", " ", ""), "Every call");
        assert_eq!(said("get", "a.test", "/v1/*"), "GET a.test /v1/*");
        assert_eq!(said("", "", "/v1/*"), "/v1/*");
    }

    fn paused(status: Option<u16>, headers: &[(&str, &str)], body: &[u8]) -> PausedForm {
        PausedForm::new(PausedCall {
            id: 1,
            message: PausedMessage {
                method: "GET".into(),
                url: "http://a.test/".into(),
                status,
                headers: headers
                    .iter()
                    .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                    .collect(),
                body: body.to_vec(),
            },
            until: 0,
        })
    }

    #[test]
    fn an_unedited_message_is_the_one_that_was_paused() {
        for body in [&b"a\r\nb\n"[..], b"", b"\xff\x00", b"one line", b"\n\n"] {
            let form = paused(Some(200), &[("X-A", "1"), ("X-A", "b: c")], body);
            assert_eq!(form.edited().unwrap(), form.call.message);
        }
    }

    #[test]
    fn edits_are_applied_or_named_when_wrong() {
        let mut form = paused(None, &[("X-A", "1")], b"old");
        let body = form.body.as_mut().unwrap();
        body.perform(Action::SelectAll);
        body.perform(Action::Edit(Edit::Paste(std::sync::Arc::new("new".into()))));
        assert_eq!(form.edited().unwrap().body, b"new");
        form.url = "nowhere".into();
        assert!(form.edited().unwrap_err().contains("URL"));
        form.url = "http://a.test/".into();
        form.headers = Content::with_text("X-A: 1\n\nnonsense");
        assert!(form.edited().unwrap_err().contains("line 3"));
        let compressed = paused(Some(200), &[("Content-Encoding", "gzip")], b"text");
        assert!(compressed.body.is_none());
    }
}
