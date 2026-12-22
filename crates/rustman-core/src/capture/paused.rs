/// A request or response a breakpoint holds, as it can be edited.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PausedMessage {
    pub method: String,
    pub url: String,
    /// Set for a response.
    pub status: Option<u16>,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// A call that waits at a breakpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PausedCall {
    pub id: u64,
    pub message: PausedMessage,
    /// When it goes on by itself, in milliseconds since the Unix epoch.
    pub until: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Goes on unchanged.
    Continue,
    ContinueWith(Box<PausedMessage>),
    /// The client gets an error instead.
    Abort,
}
