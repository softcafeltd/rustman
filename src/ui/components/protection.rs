use iced::widget::checkbox;
use iced::{Color, Element};

use crate::domain::environment::AppEnvironment;
use crate::message::Message;
use crate::ui::components::kv_table::checkbox_style;
use crate::ui::theme::{SPACE_MD, TEXT_SM, Tokens, contrast};

pub const ENVIRONMENT_COLORS: [(&str, &str); 6] = [
    ("Red", "#c4314b"),
    ("Orange", "#c2570c"),
    ("Amber", "#b7791f"),
    ("Green", "#2e7d32"),
    ("Blue", "#2563eb"),
    ("Purple", "#7c3aed"),
];

const CHECKBOX: f32 = 14.0;

pub fn marker(t: &Tokens, env: &AppEnvironment) -> Option<Color> {
    env.color
        .as_deref()
        .and_then(|hex| hex.parse().ok())
        .or_else(|| env.protected.then_some(t.error_fill))
}

pub fn ink_on(fill: Color) -> Color {
    if contrast(Color::WHITE, fill) >= contrast(Color::BLACK, fill) {
        Color::WHITE
    } else {
        Color::BLACK
    }
}

pub fn confirmation_checkbox<'a>(
    t: &'a Tokens,
    label: String,
    checked: bool,
    on_toggle: Message,
) -> Element<'a, Message> {
    checkbox(checked)
        .label(label)
        .on_toggle(move |_| on_toggle.clone())
        .size(CHECKBOX)
        .spacing(SPACE_MD)
        .text_size(TEXT_SM)
        .style(move |_, status| iced::widget::checkbox::Style {
            text_color: Some(t.text),
            ..checkbox_style(t, status)
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_offered_color_parses_and_carries_readable_text() {
        for (name, hex) in ENVIRONMENT_COLORS {
            let fill: Color = hex.parse().unwrap();
            assert!(contrast(ink_on(fill), fill) >= 4.5, "{name}");
        }
    }

    #[test]
    fn a_protected_environment_is_marked_even_when_its_color_is_unreadable() {
        let t = Tokens::for_theme(0);
        let mut env = AppEnvironment::default();
        assert_eq!(marker(t, &env), None);
        env.protected = true;
        env.color = Some("teal-ish".into());
        assert_eq!(marker(t, &env), Some(t.error_fill));
    }
}
