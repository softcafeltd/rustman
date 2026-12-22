use super::Capture;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CaptureKind {
    #[default]
    All,
    /// Calls that sent or got JSON.
    Json,
    /// Calls that failed or were answered with 400 or more.
    Errors,
}

/// Which captures are listed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CaptureSearch {
    pub kind: CaptureKind,
    /// Words that must all be in the method, URL, status or response type.
    pub text: String,
}

impl CaptureSearch {
    /// The ids of the captures that match, in their order.
    pub fn ids<'a>(&self, captures: impl IntoIterator<Item = &'a Capture>) -> Vec<u64> {
        let text = self.text.to_lowercase();
        let words: Vec<&str> = text.split_whitespace().collect();
        captures
            .into_iter()
            .filter(|capture| self.kind.includes(capture) && has_words(capture, &words))
            .map(|capture| capture.id)
            .collect()
    }
}

impl CaptureKind {
    fn includes(self, capture: &Capture) -> bool {
        match self {
            Self::All => true,
            Self::Json => is_json(capture.response_type()) || is_json(capture.request_type()),
            Self::Errors => capture.has_failed(),
        }
    }
}

fn is_json(content_type: &str) -> bool {
    content_type.to_ascii_lowercase().contains("json")
}

fn has_words(capture: &Capture, words: &[&str]) -> bool {
    if words.is_empty() {
        return true;
    }
    let status = capture
        .status
        .map(|status| status.to_string())
        .unwrap_or_default();
    let searched = format!(
        "{} {} {status} {}",
        capture.method,
        capture.url,
        capture.response_type()
    )
    .to_lowercase();
    words.iter().all(|word| searched.contains(word))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capture(id: u64, method: &str, url: &str, status: u16, content_type: &str) -> Capture {
        Capture {
            id,
            method: method.into(),
            url: url.into(),
            status: Some(status),
            response_headers: vec![("Content-Type".into(), content_type.into())],
            ..Capture::default()
        }
    }

    #[test]
    fn captures_are_listed_by_kind_and_by_every_word() {
        let mut failed = capture(4, "GET", "http://down.test/", 0, "");
        failed.status = None;
        failed.error = Some("refused".into());
        let captures = [
            capture(1, "GET", "https://api.test/Users", 200, "application/json"),
            capture(2, "POST", "https://api.test/users", 500, "text/html"),
            capture(3, "GET", "https://cdn.test/logo.png", 200, "image/png"),
            failed,
        ];
        let ids = |kind, text: &str| {
            CaptureSearch {
                kind,
                text: text.into(),
            }
            .ids(&captures)
        };
        assert_eq!(ids(CaptureKind::All, "  "), [1, 2, 3, 4]);
        assert_eq!(ids(CaptureKind::All, "users"), [1, 2]);
        assert_eq!(ids(CaptureKind::All, "post USERS 500"), [2]);
        assert_eq!(ids(CaptureKind::All, "png"), [3]);
        assert_eq!(ids(CaptureKind::Json, ""), [1]);
        assert_eq!(ids(CaptureKind::Errors, ""), [2, 4]);
        assert_eq!(ids(CaptureKind::Errors, "api"), [2]);
    }
}
