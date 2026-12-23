//! Input styles. Fields have a hairline border that strengthens on hover
//! and focus (the caret marks focus, there is no ring); table cells have no
//! border at all.

use iced::widget::pick_list;
use iced::widget::text_input::{Status, Style};
use iced::{Background, Border, Color};

use crate::ui::components::Surface;
use crate::ui::theme::{RADIUS_SM, Tokens};

/// A standalone field on the canvas (URL, search, sidebar inputs).
pub fn field(t: &Tokens, status: Status) -> Style {
    field_on(t, status, Surface::Canvas)
}

/// A standalone field on `surface` (dialog inputs sit on raised).
pub fn field_on(t: &Tokens, status: Status, surface: Surface) -> Style {
    let is_locked = surface == Surface::Raised && status == Status::Disabled;
    Style {
        background: Background::Color(match surface {
            Surface::Canvas => t.surface,
            Surface::Raised if is_locked => Color::TRANSPARENT,
            Surface::Raised => t.canvas,
        }),
        border: Border {
            color: field_border(
                t,
                surface,
                !matches!(status, Status::Active | Status::Disabled),
            ),
            width: 1.0,
            radius: RADIUS_SM.into(),
        },
        icon: t.text_muted,
        placeholder: t.text_subtle,
        value: if is_locked {
            t.on_raised.text_muted
        } else {
            t.text
        },
        selection: selection(t),
    }
}

/// A field's border: the hairline at rest, stronger while hovered or focused.
/// On raised, where the fill is close to the dialog's own, it is one step
/// stronger throughout.
pub fn field_border(t: &Tokens, surface: Surface, engaged: bool) -> Color {
    match (surface, engaged) {
        (Surface::Canvas, false) => t.border,
        (Surface::Canvas, true) | (Surface::Raised, false) => t.border_strong,
        (Surface::Raised, true) => t.text_subtle,
    }
}

/// The closed face of a dropdown in a dialog, drawn like the fields there.
pub fn picker(t: &Tokens, status: pick_list::Status) -> pick_list::Style {
    pick_list::Style {
        text_color: t.text,
        placeholder_color: t.text_subtle,
        handle_color: t.text_muted,
        background: Background::Color(t.canvas),
        border: Border {
            color: field_border(
                t,
                Surface::Raised,
                !matches!(status, pick_list::Status::Active),
            ),
            width: 1.0,
            radius: RADIUS_SM.into(),
        },
    }
}

/// An editable table cell: no border, no fill, in every state.
pub fn cell(t: &Tokens, _status: Status) -> Style {
    Style {
        background: Background::Color(Color::TRANSPARENT),
        border: Border::default(),
        icon: t.text_muted,
        placeholder: t.text_subtle,
        value: t.text,
        selection: selection(t),
    }
}

pub fn selection(t: &Tokens) -> Color {
    Color {
        a: 0.28,
        ..t.accent
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_strengthens_the_border_without_an_accent_ring() {
        let t = Tokens::for_theme(0);
        assert_eq!(field(t, Status::Active).border.color, t.border);
        assert_eq!(field(t, Status::Hovered).border.color, t.border_strong);
        let focused = field(t, Status::Focused { is_hovered: false });
        assert_eq!(focused.border.color, t.border_strong);
        assert!((focused.border.width - 1.0).abs() < f32::EPSILON);
        assert_eq!(
            focused.background,
            field(t, Status::Active).background,
            "no fill change"
        );
    }

    #[test]
    fn dialog_fields_look_open_until_they_are_locked() {
        for index in 0..crate::ui::theme::THEMES.len() {
            let t = Tokens::for_theme(index);
            let open = field_on(t, Status::Active, Surface::Raised);
            assert_eq!(open.background, Background::Color(t.canvas));
            assert_eq!(open.border.color, t.border_strong);
            let focused = field_on(t, Status::Focused { is_hovered: false }, Surface::Raised);
            assert_eq!(focused.border.color, t.text_subtle);
            let picker = picker(t, pick_list::Status::Active);
            assert_eq!(picker.background, open.background);
            assert_eq!(picker.border, open.border);
            let locked = field_on(t, Status::Disabled, Surface::Raised);
            assert_eq!(locked.background, Background::Color(Color::TRANSPARENT));
            assert_ne!(locked.value, open.value);
        }
    }

    #[test]
    fn table_cells_are_borderless_in_every_state() {
        let t = Tokens::for_theme(7);
        for status in [
            Status::Active,
            Status::Hovered,
            Status::Focused { is_hovered: true },
            Status::Disabled,
        ] {
            let s = cell(t, status);
            assert!((s.border.width).abs() < f32::EPSILON, "{status:?}");
            assert_eq!(s.background, Background::Color(Color::TRANSPARENT));
        }
    }
}
