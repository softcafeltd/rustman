use iced::widget::{Space, column, container, row, text, text_input};
use iced::{Alignment, Element, Length};
use rustman_core::domain::environment::Scope;

use crate::message::{Message, VarCardMsg};
use crate::state::var_card::VarCard;
use crate::ui::components::Surface;
use crate::ui::components::button::{Size, Variant, button};
use crate::ui::components::{field, menu};
use crate::ui::theme::{MONO, SPACE_MD, SPACE_XS, TEXT_CAPTION, TEXT_SM, Tokens};
use crate::ui::widgets::var_hover::{Card, FieldText, var_hover};

const CARD_WIDTH: f32 = 300.0;

#[derive(Clone, Copy)]
pub struct Vars<'a> {
    pub card: Option<&'a VarCard>,
    pub tab_id: &'a str,
    pub t: &'a Tokens,
}

impl<'a> Vars<'a> {
    pub fn wrap(self, content: impl Into<Element<'a, Message>>, field: String, text: FieldText<'a>) -> Element<'a, Message> {
        let card = self.card.filter(|card| card.is_for(self.tab_id, &field)).map(|card| Card {
            name: card.name.as_str(),
            panel: view(card, self.t),
            pinned: card.edited(),
        });
        var_hover(
            content,
            text,
            move |name| Message::VarCard(VarCardMsg::Opened { field: field.clone(), name }),
            card,
            Message::VarCard(VarCardMsg::Closed),
        )
    }
}

pub fn value_text(value: &str) -> FieldText<'_> {
    FieldText {
        value,
        font: Some(MONO),
        size: TEXT_SM,
        pad_x: SPACE_MD,
        scrolls: true,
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
    let source_color = if undefined { t.status.warning } else { t.text_muted };
    let head = row![
        text(card.name.as_str()).font(MONO).size(TEXT_SM).color(t.text),
        Space::new().width(Length::Fill),
        text(source(&card.scope)).size(TEXT_CAPTION).color(source_color),
    ]
    .spacing(SPACE_MD)
    .align_y(Alignment::Center);
    let mut body = column![head].spacing(SPACE_MD);
    if card.scope == Scope::Dynamic {
        let example = rustman_core::dynamic::resolve(&card.name).unwrap_or_default();
        body = body.push(text(format!("For example: {example}")).font(MONO).size(TEXT_CAPTION).color(t.text_muted));
        body = body.push(text("A new value is made each time the request is sent.").size(TEXT_CAPTION).color(t.text_muted));
        return panel(body, t);
    }
    let mut input = text_input("Value", &card.draft)
        .font(MONO)
        .size(TEXT_SM)
        .padding([SPACE_XS, SPACE_MD])
        .style(move |_, status| field::field_on(t, status, Surface::Raised));
    if card.editable() {
        input = input
            .on_input(|draft| Message::VarCard(VarCardMsg::DraftChanged(draft)))
            .on_submit(Message::VarCard(VarCardMsg::Saved));
    }
    body = body.push(input);
    if undefined {
        let mut choices = row![text("Add to").size(TEXT_CAPTION).color(t.text_muted)]
            .spacing(SPACE_XS)
            .align_y(Alignment::Center);
        for target in &card.targets {
            let variant = if card.target == Some(*target) { Variant::Secondary } else { Variant::Ghost };
            choices = choices.push(
                button(t, target.label(), variant, Size::Compact).on_press(Message::VarCard(VarCardMsg::TargetChosen(*target))),
            );
        }
        body = body.push(choices);
    }
    let save_label = if undefined { "Add" } else { "Save" };
    let can_save = card.editable() && (undefined || card.edited());
    let mut actions = row![Space::new().width(Length::Fill)].spacing(SPACE_XS).align_y(Alignment::Center);
    if !undefined {
        actions = actions.push(button(t, "Edit all…", Variant::Ghost, Size::Compact).on_press(Message::VarCard(VarCardMsg::EditAll)));
    }
    actions = actions.push(
        button(t, save_label, Variant::Primary, Size::Compact).on_press_maybe(can_save.then_some(Message::VarCard(VarCardMsg::Saved))),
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
