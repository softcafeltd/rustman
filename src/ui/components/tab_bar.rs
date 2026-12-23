//! The 32 px tab bar used by each pane: tabs on the left as a segmented
//! control, an optional trailing area (status, actions, a body-type menu)
//! on the right, a hairline along the bottom. The trailing area gets a line
//! of its own when it doesn't fit beside the tabs. A bar of captions only
//! ("Response") keeps the plain label.

use iced::widget::{button, container, row, text};
use iced::{Alignment, Color, Element, Length};

use crate::ui::components::segmented::{self, segmented};
use crate::ui::components::{scroll, status_dot};
use crate::ui::theme::{
    CONTROL_SM, HAIRLINE, RADIUS_PILL, SEGMENT_INSET, SPACE_LG, SPACE_MD, SPACE_XL, TAB_BAR_HEIGHT,
    TEXT_CAPTION, TEXT_SM, Tokens,
};
use crate::ui::widgets::wrapping_bar::{Frame, wrapping_bar};

/// Tight enough for a request's eight tabs in a pane of the default width.
const SEGMENT_PADDING: f32 = SPACE_LG - 2.0;

pub struct Tab<'a, M> {
    label: &'a str,
    count: Option<usize>,
    dot: Option<Color>,
    active: bool,
    on_press: Option<M>,
}

impl<'a, M> Tab<'a, M> {
    pub fn new(label: &'a str, on_press: M) -> Self {
        Tab {
            label,
            count: None,
            dot: None,
            active: false,
            on_press: Some(on_press),
        }
    }

    /// A caption in tab position that can't be selected ("Response").
    pub fn caption(label: &'a str) -> Self {
        Tab {
            label,
            count: None,
            dot: None,
            active: false,
            on_press: None,
        }
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// A muted count after the label; zero shows nothing.
    pub fn count(mut self, n: usize) -> Self {
        self.count = (n > 0).then_some(n);
        self
    }

    /// A status dot before the label (passed / failed tests).
    pub fn dot(mut self, color: Option<Color>) -> Self {
        self.dot = color;
        self
    }
}

pub struct TabBar<'a, M> {
    tokens: &'a Tokens,
    tabs: Vec<Tab<'a, M>>,
    trailing: Option<Element<'a, M>>,
}

impl<'a, M: Clone + 'a> TabBar<'a, M> {
    pub fn new(tokens: &'a Tokens) -> Self {
        TabBar {
            tokens,
            tabs: Vec::new(),
            trailing: None,
        }
    }

    pub fn tab(mut self, tab: Tab<'a, M>) -> Self {
        self.tabs.push(tab);
        self
    }

    pub fn trailing(mut self, content: impl Into<Element<'a, M>>) -> Self {
        self.trailing = Some(content.into());
        self
    }

    fn view(self) -> Element<'a, M> {
        let t = self.tokens;
        let tabs: Element<'a, M> = if self.tabs.iter().any(|tab| tab.on_press.is_some()) {
            let active = self.tabs.iter().position(|tab| tab.active);
            let segments = self.tabs.into_iter().fold(
                row![].padding(SEGMENT_INSET).align_y(Alignment::Center),
                |segments, tab| segments.push(segment_view(t, tab)),
            );
            segmented(
                segments,
                active,
                segmented::Colors::from_tokens(t),
                RADIUS_PILL,
            )
        } else {
            self.tabs
                .into_iter()
                .fold(row![].spacing(SPACE_XL), |captions, tab| {
                    captions.push(caption_view(t, tab))
                })
                .into()
        };
        let line = |content| scroll::horizontal(t, container(content).center_y(TAB_BAR_HEIGHT));
        wrapping_bar(
            line(tabs),
            self.trailing.map(line),
            Frame {
                line_height: TAB_BAR_HEIGHT,
                left: SPACE_LG,
                right: SPACE_MD,
                gap: SPACE_XL,
                rule: HAIRLINE,
                rule_color: t.border,
            },
        )
    }
}

impl<'a, M: Clone + 'a> From<TabBar<'a, M>> for Element<'a, M> {
    fn from(bar: TabBar<'a, M>) -> Self {
        bar.view()
    }
}

fn tab_label<'a, M: 'a>(t: &'a Tokens, tab: &Tab<'a, M>) -> iced::widget::Row<'a, M> {
    let mut label = row![].spacing(SPACE_MD - 2.0).align_y(Alignment::Center);
    if let Some(color) = tab.dot {
        label = label.push(status_dot::dot(color));
    }
    label = label.push(text(tab.label).size(TEXT_SM));
    if let Some(n) = tab.count {
        label = label.push(
            text(crate::ui::format::count(n))
                .size(TEXT_CAPTION)
                .color(t.text_muted),
        );
    }
    label
}

fn segment_view<'a, M: Clone + 'a>(t: &'a Tokens, tab: Tab<'a, M>) -> Element<'a, M> {
    let active = tab.active;
    let segment = button(container(tab_label(t, &tab)).center_y(Length::Fill))
        .height(CONTROL_SM)
        .padding([0.0, SEGMENT_PADDING])
        .on_press_maybe(tab.on_press)
        .style(move |_, status| style(t, status, active));
    crate::ui::components::hover_box::hover_box(segment, move |hovered| container::Style {
        background: (hovered && !active).then_some(iced::Background::Color(
            segmented::Colors::from_tokens(t).hover,
        )),
        border: iced::Border {
            radius: RADIUS_PILL.into(),
            ..Default::default()
        },
        ..Default::default()
    })
}

fn caption_view<'a, M: Clone + 'a>(t: &'a Tokens, tab: Tab<'a, M>) -> Element<'a, M> {
    let label = tab_label(t, &tab);
    container(label)
        .center_y(TAB_BAR_HEIGHT)
        .style(move |_| container::Style {
            text_color: Some(t.text_muted),
            ..Default::default()
        })
        .into()
}

fn style(
    t: &Tokens,
    status: iced::widget::button::Status,
    active: bool,
) -> iced::widget::button::Style {
    use iced::widget::button::Status;
    iced::widget::button::Style {
        background: None,
        text_color: match status {
            _ if active => t.text,
            Status::Hovered | Status::Pressed => t.text,
            _ => t.text_muted,
        },
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::button::Status;

    #[test]
    fn active_and_hovered_tabs_read_as_text_others_muted() {
        let t = Tokens::for_theme(0);
        assert_eq!(style(t, Status::Active, true).text_color, t.text);
        assert_eq!(style(t, Status::Hovered, false).text_color, t.text);
        assert_eq!(style(t, Status::Active, false).text_color, t.text_muted);
        assert_eq!(
            style(t, Status::Disabled, false).text_color,
            t.text_muted,
            "captions stay muted"
        );
    }

    #[test]
    fn zero_counts_are_hidden() {
        let tab: Tab<()> = Tab::new("Headers", ()).count(0);
        assert!(tab.count.is_none());
        assert_eq!(Tab::new("Headers", ()).count(6).count, Some(6));
    }
}
