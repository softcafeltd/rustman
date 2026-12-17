use std::rc::Rc;

use iced::widget::{Space, column, container, row, text, text_input};
use iced::{Alignment, Element, Length};
use iced_code_editor::{CodeEditor, Decoration};
use rustman_core::domain::environment::Scope;

use crate::message::{Message, VarCardMsg};
use crate::state::var_card::VarCard;
use crate::ui::components::Surface;
use crate::ui::components::button::{Size, Variant, button};
use crate::ui::components::icon_button::{IconSize, icon_button};
use crate::ui::components::{field, menu};
use crate::ui::icons;
use crate::ui::theme::{MONO, SPACE_MD, SPACE_XS, TEXT_CAPTION, TEXT_SM, Tokens};
use crate::ui::widgets::var_hover::{
    Card, FieldText, Locator, Overdraw, VariableColors, var_hover, var_hover_at,
};

const CARD_WIDTH: f32 = 300.0;
const SPAN_LINE_SHIFT: usize = 24;

fn columns_of(line: &str) -> Vec<(usize, usize, String)> {
    rustman_core::template::variable_spans(line)
        .into_iter()
        .map(|(range, name)| {
            (
                line[..range.start].chars().count(),
                line[..range.end].chars().count(),
                name,
            )
        })
        .collect()
}

fn decorations(colors: &VariableColors, line: &str) -> Vec<Decoration> {
    columns_of(line)
        .into_iter()
        .map(|(start_col, end_col, name)| Decoration {
            start_col,
            end_col,
            color: colors.color_of(&name),
        })
        .collect()
}

#[derive(Clone)]
pub struct Vars<'a> {
    pub card: Option<&'a VarCard>,
    pub tab_id: &'a str,
    pub t: &'a Tokens,
    pub colors: Rc<VariableColors>,
}

impl<'a> Vars<'a> {
    fn card_for(&self, field: &str) -> Option<Card<'a, Message>> {
        let t = self.t;
        self.card
            .filter(|card| card.is_for(self.tab_id, field))
            .map(|card| Card {
                name: card.name.as_str(),
                panel: view(card, t),
                pinned: card.edited(),
            })
    }

    pub fn wrap_editor(
        &self,
        content: Element<'a, Message>,
        field: String,
        editor: &'a CodeEditor,
    ) -> Element<'a, Message> {
        let colors = self.colors.clone();
        let revision = colors.revision();
        editor.set_decorator(
            Some(Rc::new(move |line| decorations(&colors, line))),
            revision,
        );
        let locator = Locator {
            hit: Box::new(move |at| {
                let (line, column) = editor.position_under(at.x, at.y)?;
                let (start, _, name) = columns_of(editor.line_text(line)?)
                    .into_iter()
                    .find(|(s, e, _)| (*s..*e).contains(&column))?;
                Some(((line << SPAN_LINE_SHIFT) | start, name))
            }),
            anchor: Box::new(move |key, name| {
                let (line, start) = (key >> SPAN_LINE_SHIFT, key & ((1 << SPAN_LINE_SHIFT) - 1));
                let (_, end, _) = columns_of(editor.line_text(line)?)
                    .into_iter()
                    .find(|(s, _, n)| *s == start && n == name)?;
                editor.span_rect(line, start, end)
            }),
        };
        let card = self.card_for(&field);
        var_hover_at(
            content,
            locator,
            move |name| {
                Message::VarCard(VarCardMsg::Opened {
                    field: field.clone(),
                    name,
                })
            },
            card,
            Message::VarCard(VarCardMsg::Closed),
        )
    }

    pub fn wrap(
        &self,
        content: impl Into<Element<'a, Message>>,
        field: String,
        text: FieldText<'a>,
    ) -> Element<'a, Message> {
        let card = self.card_for(&field);
        var_hover(
            content,
            text,
            move |name| {
                Message::VarCard(VarCardMsg::Opened {
                    field: field.clone(),
                    name,
                })
            },
            card,
            Message::VarCard(VarCardMsg::Closed),
        )
    }
}

impl Vars<'_> {
    pub fn text<'b>(
        &self,
        value: &'b str,
        font: Option<iced::Font>,
        size: f32,
        pad_x: f32,
        text_color: iced::Color,
        overdraw: Option<Overdraw>,
    ) -> FieldText<'b> {
        FieldText {
            value,
            font,
            size,
            pad_x,
            scrolls: true,
            masked: false,
            text_color,
            overdraw,
            colors: Some(self.colors.clone()),
        }
    }

    pub fn value_text<'b>(&self, value: &'b str, overdraw: Overdraw) -> FieldText<'b> {
        self.text(
            value,
            Some(MONO),
            TEXT_SM,
            SPACE_MD,
            self.t.text,
            Some(overdraw),
        )
    }
}

fn source(scope: &Scope) -> String {
    match scope {
        Scope::Environment(name) if name.is_empty() => "From the active environment".to_owned(),
        Scope::Environment(name) => format!("From environment {name}"),
        Scope::Collection => "From the collection".to_owned(),
        Scope::Globals => "From globals".to_owned(),
        Scope::Dynamic => "Built-in, generated at send".to_owned(),
        Scope::Undefined => "Not defined".to_owned(),
    }
}

pub fn view<'a>(card: &'a VarCard, t: &'a Tokens) -> Element<'a, Message> {
    let undefined = card.scope == Scope::Undefined;
    let source_color = if undefined {
        t.status.warning
    } else {
        t.text_muted
    };
    let head = row![
        text(card.name.as_str())
            .font(MONO)
            .size(TEXT_SM)
            .color(t.text),
        Space::new().width(Length::Fill),
        text(source(&card.scope))
            .size(TEXT_CAPTION)
            .color(source_color),
    ]
    .spacing(SPACE_MD)
    .align_y(Alignment::Center);
    let mut body = column![head].spacing(SPACE_MD);
    if card.scope == Scope::Dynamic {
        let example = rustman_core::dynamic::resolve(&card.name).unwrap_or_default();
        body = body.push(
            text(format!("For example: {example}"))
                .font(MONO)
                .size(TEXT_CAPTION)
                .color(t.text_muted),
        );
        body = body.push(
            text("A new value is made each time the request is sent.")
                .size(TEXT_CAPTION)
                .color(t.text_muted),
        );
        return panel(body, t);
    }
    let mut input = text_input("Value", &card.draft)
        .secure(card.masked())
        .font(MONO)
        .size(TEXT_SM)
        .padding([SPACE_XS, SPACE_MD])
        .style(move |_, status| field::field_on(t, status, Surface::Raised));
    if card.editable() {
        input = input
            .on_input(|draft| Message::VarCard(VarCardMsg::DraftChanged(draft)))
            .on_submit(Message::VarCard(VarCardMsg::Saved));
    }
    let mut value_row = row![input.width(Length::Fill)]
        .spacing(SPACE_XS)
        .align_y(Alignment::Center);
    if card.secret {
        let icon = if card.revealed {
            icons::eye_closed()
        } else {
            icons::eye()
        };
        value_row = value_row.push(
            icon_button(t, icon.size(TEXT_SM), IconSize::Small)
                .on_press(Message::VarCard(VarCardMsg::RevealToggled)),
        );
    }
    body = body.push(value_row);
    if undefined {
        let mut choices = row![text("Add to").size(TEXT_CAPTION).color(t.text_muted)]
            .spacing(SPACE_XS)
            .align_y(Alignment::Center);
        for target in &card.targets {
            let variant = if card.target == Some(*target) {
                Variant::Secondary
            } else {
                Variant::Ghost
            };
            choices = choices.push(
                button(t, target.label(), variant, Size::Compact)
                    .on_press(Message::VarCard(VarCardMsg::TargetChosen(*target))),
            );
        }
        if card.can_choose_secret() {
            let variant = if card.secret {
                Variant::Secondary
            } else {
                Variant::Ghost
            };
            choices = choices.push(
                button(t, "Secret", variant, Size::Compact)
                    .on_press(Message::VarCard(VarCardMsg::SecretToggled)),
            );
        }
        body = body.push(choices);
    }
    let save_label = if undefined { "Add" } else { "Save" };
    let can_save = card.editable() && (undefined || card.edited());
    let mut actions = row![Space::new().width(Length::Fill)]
        .spacing(SPACE_XS)
        .align_y(Alignment::Center);
    if !undefined {
        actions = actions.push(
            button(t, "Edit all…", Variant::Ghost, Size::Compact)
                .on_press(Message::VarCard(VarCardMsg::EditAll)),
        );
    }
    actions = actions.push(
        button(t, save_label, Variant::Primary, Size::Compact)
            .on_press_maybe(can_save.then_some(Message::VarCard(VarCardMsg::Saved))),
    );
    body = body.push(actions);
    panel(body, t)
}

fn panel<'a>(body: iced::widget::Column<'a, Message>, t: &'a Tokens) -> Element<'a, Message> {
    container(body)
        .padding(SPACE_MD)
        .width(CARD_WIDTH)
        .style(move |_| menu::panel_style(t))
        .into()
}
