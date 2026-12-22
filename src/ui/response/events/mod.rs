use iced::Element;
use iced::widget::column;

use crate::message::Message;
use crate::state::message_log::LiveStream;
use crate::ui::components::status_dot;
use crate::ui::components::tab_bar::{Tab, TabBar};
use crate::ui::message_log::{self, Words};
use crate::ui::theme::Tokens;

const WORDS: Words = Words {
    one: "event",
    empty: "The stream is open. Events show here as they arrive.",
    is_two_way: false,
};

const CALL_WORDS: Words = Words {
    one: "message",
    empty: "The call is open. Messages show here as they are sent and arrive.",
    is_two_way: true,
};

/// What the tab with the log is called.
pub fn title(stream: &LiveStream) -> &'static str {
    if stream.is_call { "Messages" } else { "Events" }
}

/// The whole pane while the stream is open.
pub fn live<'a>(stream: &'a LiveStream, t: &'a Tokens) -> Element<'a, Message> {
    let mut bar = TabBar::new(t).tab(Tab::caption(title(stream)));
    if !stream.status_text.is_empty() {
        bar = bar.trailing(status_dot::status_text(
            t,
            stream.status_text.as_str(),
            t.status_color(stream.status),
        ));
    }
    column![bar, view(stream, t)].into()
}

pub fn view<'a>(stream: &'a LiveStream, t: &'a Tokens) -> Element<'a, Message> {
    let words = if stream.is_call { &CALL_WORDS } else { &WORDS };
    message_log::view(&stream.log, words, t)
}
