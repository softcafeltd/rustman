//! Status dots, and colored text on a tinted pill ("200 OK").

use iced::widget::{Space, container, text};
use iced::{Background, Border, Color, Element};

use crate::ui::theme::{
    DOT, MONO, RADIUS_PILL, SPACE_MD, SPACE_XS, TEXT_CAPTION, TEXT_SM, Tokens, UI_FONT_MEDIUM,
    readable,
};

pub fn dot<'a, M: 'a>(color: Color) -> Element<'a, M> {
    container(Space::new().width(DOT).height(DOT))
        .style(move |_| container::Style {
            background: Some(Background::Color(color)),
            border: Border {
                radius: (DOT / 2.0).into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .into()
}

pub fn status_text<'a, M: 'a>(
    t: &Tokens,
    label: impl text::IntoFragment<'a>,
    color: Color,
) -> Element<'a, M> {
    let (fg, bg) = pill_colors(t.canvas, color);
    badge(
        text(label).size(TEXT_SM).font(UI_FONT_MEDIUM).color(fg),
        bg,
        SPACE_MD,
    )
    .into()
}

pub fn method_badge<'a, M: 'a>(t: &Tokens, method: &str, width: f32) -> Element<'a, M> {
    let (fg, bg) = pill_colors(t.sidebar, t.method_color(method));
    container(badge(
        text(method.to_owned())
            .size(TEXT_CAPTION)
            .font(MONO)
            .color(fg),
        bg,
        BADGE_INLINE,
    ))
    .width(width)
    .into()
}

pub const BADGE_INLINE: f32 = SPACE_XS;

pub fn pill_colors(under: Color, color: Color) -> (Color, Color) {
    let bg = over(
        under,
        Color {
            a: BADGE_TINT,
            ..color
        },
    );
    (readable(color, bg, 4.5), bg)
}

pub fn badge<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    fill: Color,
    inline_padding: f32,
) -> iced::widget::Container<'a, M> {
    container(content)
        .padding([1.0, inline_padding])
        .style(move |_| container::Style {
            background: Some(Background::Color(fill)),
            border: Border {
                radius: RADIUS_PILL.into(),
                ..Default::default()
            },
            ..Default::default()
        })
}

fn over(bg: Color, fg: Color) -> Color {
    Color::from_rgb(
        bg.r + (fg.r - bg.r) * fg.a,
        bg.g + (fg.g - bg.g) * fg.a,
        bg.b + (fg.b - bg.b) * fg.a,
    )
}

const BADGE_TINT: f32 = 0.14;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::{THEMES, contrast};

    #[test]
    fn status_text_reads_on_its_tinted_pill() {
        for (i, spec) in THEMES.iter().enumerate() {
            let t = Tokens::for_theme(i);
            for code in [200, 301, 404, 500, 0] {
                let (fg, bg) = pill_colors(t.canvas, t.status_color(code));
                let ratio = contrast(fg, bg);
                assert!(
                    ratio >= 4.5,
                    "{}: status {code} on its pill {ratio:.2}:1",
                    spec.name
                );
            }
        }
    }
}
