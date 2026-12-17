use iced::widget::{column, row, svg, text};
use iced::{Alignment, Element};

use crate::message::Message;
use crate::ui::theme::{
    CONTROL_LG, SPACE_LG, SPACE_XL, SPACE_XS, TEXT_LG, TEXT_SM, Tokens, UI_FONT_MEDIUM,
};

const LOGO: &[u8] = include_bytes!("../../../public/rustman-logo.svg");

pub fn view<'a>(t: &'static Tokens) -> Element<'a, Message> {
    column![
        row![
            svg(svg::Handle::from_memory(LOGO)).width(CONTROL_LG).height(CONTROL_LG),
            column![
                text(format!("Rustman {}", env!("CARGO_PKG_VERSION"))).size(TEXT_LG).font(UI_FONT_MEDIUM).color(t.text),
                text("A native API client. Everything stays on this machine: no account, no telemetry, no update checks.")
                    .size(TEXT_SM)
                    .color(t.on_raised.text_muted),
            ]
            .spacing(SPACE_XS / 2.0),
        ]
        .spacing(SPACE_LG)
        .align_y(Alignment::Center),
        text("Built in Rust with iced").size(TEXT_SM).color(t.text_subtle),
    ]
    .spacing(SPACE_XL)
    .into()
}
