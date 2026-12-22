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

/// The whole pane while the stream is open.
pub fn live<'a>(stream: &'a LiveStream, t: &'a Tokens) -> Element<'a, Message> {
    let bar = TabBar::new(t)
        .tab(Tab::caption("Events"))
        .trailing(status_dot::status_text(
            t,
            stream.status_text.as_str(),
            t.status_color(stream.status),
        ));
    column![bar, view(stream, t)].into()
}

pub fn view<'a>(stream: &'a LiveStream, t: &'a Tokens) -> Element<'a, Message> {
    message_log::view(&stream.log, &WORDS, t)
}
