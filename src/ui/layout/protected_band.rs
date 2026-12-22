use iced::widget::{Space, button, container, row, text};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding};

use crate::app::AppState;
use crate::message::{Message, ProtectionMsg};
use crate::ui::components::protection::{ink_on, marker};
use crate::ui::icons;
use crate::ui::theme::{
    CONTROL_SM, HAIRLINE, ICON_SM, RADIUS_XS, SPACE_LG, SPACE_MD, SPACE_XL, TEXT_SM, UI_FONT_MEDIUM,
};

const HOVER_TINT: f32 = 0.18;

pub(super) fn view(state: &AppState) -> Option<Element<'_, Message>> {
    let env = state.active_env().filter(|env| env.protected)?;
    let fill = marker(state.tokens(), env)?;
    let ink = ink_on(fill);
    let mut content = row![
        icons::lock().size(ICON_SM).color(ink),
        text(format!("{} is protected", env.name))
            .size(TEXT_SM)
            .font(UI_FONT_MEDIUM)
            .color(ink)
            .wrapping(iced_core::text::Wrapping::None),
        Space::new().width(Length::Fill),
    ]
    .spacing(SPACE_MD)
    .align_y(Alignment::Center);
    let now_ms = rustman_core::time::now_millis();
    content = match state.protection.snoozed_until(&env.id, now_ms) {
        Some(until) => content
            .push(
                text(format!("Not asking until {}", clock(until)))
                    .size(TEXT_SM)
                    .color(ink),
            )
            .push(ask_again(ink, env.id.clone())),
        None => content.push(
            text("Asks before POST, PUT, PATCH and DELETE")
                .size(TEXT_SM)
                .color(ink)
                .wrapping(iced_core::text::Wrapping::None),
        ),
    };
    Some(
        container(content)
            .width(Length::Fill)
            .height(CONTROL_SM)
            .align_y(Alignment::Center)
            .padding(Padding {
                left: SPACE_XL,
                right: SPACE_LG,
                ..Padding::ZERO
            })
            .clip(true)
            .style(move |_| container::Style {
                background: Some(Background::Color(fill)),
                ..Default::default()
            })
            .into(),
    )
}

fn clock(at_ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(at_ms).map_or_else(String::new, |at| {
        at.with_timezone(&chrono::Local).format("%H:%M").to_string()
    })
}

fn ask_again<'a>(ink: Color, env_id: String) -> Element<'a, Message> {
    button(text("Ask again").size(TEXT_SM).font(UI_FONT_MEDIUM))
        .on_press(Message::Protection(ProtectionMsg::AskAgain(env_id)))
        .padding([0.0, SPACE_MD])
        .style(move |_, status| button::Style {
            background: matches!(status, button::Status::Hovered | button::Status::Pressed)
                .then_some(Background::Color(Color {
                    a: HOVER_TINT,
                    ..ink
                })),
            text_color: ink,
            border: Border {
                color: ink,
                width: HAIRLINE,
                radius: RADIUS_XS.into(),
            },
            ..Default::default()
        })
        .into()
}
