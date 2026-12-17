use iced::widget::{Space, checkbox, column, container, pick_list, row, text, text_input};
use iced::{Alignment, Element, Length};
use rustman_core::search::{Field, Hit, Part, Target};

use crate::app::AppState;
use crate::message::{FindMsg, Message};
use crate::state::find::FindState;
use crate::ui::components::button::{Size, Variant, button_on};
use crate::ui::components::icon_button::{IconSize, icon_button};
use crate::ui::components::kv_table::checkbox_style;
use crate::ui::components::menu::panel_style;
use crate::ui::components::{Surface, field, scroll, tooltip};
use crate::ui::icons;
use crate::ui::settings::switch;
use crate::ui::styles;
use crate::ui::theme::{
    SPACE_2XL, SPACE_LG, SPACE_MD, SPACE_XL, SPACE_XS, TEXT_MD, TEXT_SM, TEXT_XL, Tokens,
    UI_FONT_MEDIUM,
};

pub const PATTERN_ID: &str = "find-pattern";
const WIDTH: f32 = 980.0;
const HEIGHT: f32 = 680.0;
const SCOPE_PICKER: f32 = 220.0;
const CHECK: f32 = 16.0;

fn send(msg: FindMsg) -> Message {
    Message::Find(msg)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Scope {
    id: Option<String>,
    label: String,
}

impl std::fmt::Display for Scope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

pub fn view(state: &AppState) -> Element<'_, Message> {
    let t = state.tokens();
    let Some(find) = &state.find else {
        return Space::new().into();
    };
    let close = icon_button(t, icons::close(), IconSize::Medium).on_press(send(FindMsg::Closed));
    let head = row![
        text("Find and replace in workspace")
            .size(TEXT_XL)
            .font(UI_FONT_MEDIUM)
            .color(t.text),
        Space::new().width(Length::Fill),
        tooltip::tooltip(t, close, "Close", Some("Esc".to_owned())),
    ]
    .align_y(Alignment::Center);
    let card = container(
        column![
            head,
            inputs(t, find),
            options(state, t, find),
            actions(t, find),
            results(state, t, find)
        ]
        .spacing(SPACE_LG),
    )
    .padding(SPACE_XL)
    .width(Length::Fill)
    .max_width(WIDTH)
    .height(Length::Fill)
    .max_height(HEIGHT)
    .style(move |_| panel_style(t));
    crate::ui::widgets::overlay::modal_layer(card, send(FindMsg::Closed), t.scrim, move |card| {
        container(card)
            .center(Length::Fill)
            .padding(SPACE_2XL)
            .into()
    })
}

fn input<'a>(
    t: &'static Tokens,
    placeholder: &'static str,
    value: &'a str,
    on_input: fn(String) -> FindMsg,
) -> text_input::TextInput<'a, Message> {
    text_input(placeholder, value)
        .on_input(move |v| send(on_input(v)))
        .size(TEXT_SM)
        .padding([SPACE_XS + 1.0, SPACE_MD])
        .width(Length::Fill)
        .style(move |_: &iced::Theme, s| field::field_on(t, s, Surface::Raised))
}

fn inputs<'a>(t: &'static Tokens, find: &'a FindState) -> Element<'a, Message> {
    column![
        input(t, "Find", &find.query.pattern, FindMsg::PatternChanged)
            .id(PATTERN_ID)
            .on_submit(send(FindMsg::ReplaceSelected)),
        input(
            t,
            "Replace with",
            &find.replacement,
            FindMsg::ReplacementChanged
        ),
    ]
    .spacing(SPACE_MD)
    .into()
}

fn labelled<'a>(
    t: &'static Tokens,
    label: &'static str,
    control: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    row![
        text(label).size(TEXT_SM).color(t.on_raised.text_muted),
        control.into()
    ]
    .spacing(SPACE_XS)
    .align_y(Alignment::Center)
    .into()
}

fn options<'a>(
    state: &'a AppState,
    t: &'static Tokens,
    find: &'a FindState,
) -> Element<'a, Message> {
    let everywhere = Scope {
        id: None,
        label: "All collections".to_owned(),
    };
    let mut scopes = vec![everywhere.clone()];
    scopes.extend(state.collections.iter().map(|c| Scope {
        id: Some(c.id.clone()),
        label: c.name.clone(),
    }));
    let selected = scopes
        .iter()
        .find(|scope| scope.id == find.query.collection_id)
        .cloned()
        .unwrap_or(everywhere);
    let scope = pick_list(scopes, Some(selected), |scope: Scope| {
        send(FindMsg::ScopeChosen(scope.id))
    })
    .text_size(TEXT_SM)
    .padding([5, 10])
    .width(SCOPE_PICKER)
    .style(styles::pick_list);
    row![
        labelled(
            t,
            "Regex",
            switch(t, find.query.regex, send(FindMsg::RegexToggled))
        ),
        labelled(
            t,
            "Match case",
            switch(t, find.query.case_sensitive, send(FindMsg::CaseToggled))
        ),
        labelled(
            t,
            "Whole word",
            switch(t, find.query.whole_word, send(FindMsg::WordToggled))
        ),
        labelled(t, "In", scope),
    ]
    .spacing(SPACE_XL)
    .align_y(Alignment::Center)
    .wrap()
    .into()
}

fn actions<'a>(t: &'static Tokens, find: &'a FindState) -> Element<'a, Message> {
    let selected = find.selected_count();
    let replace = button_on(
        t,
        Surface::Raised,
        format!("Replace selected ({selected})"),
        Variant::Primary,
        Size::Regular,
    )
    .on_press_maybe((selected > 0).then(|| send(FindMsg::ReplaceSelected)));
    let all = button_on(
        t,
        Surface::Raised,
        "Select all",
        Variant::Ghost,
        Size::Regular,
    )
    .on_press(send(FindMsg::AllToggled(true)));
    let none = button_on(
        t,
        Surface::Raised,
        "Select none",
        Variant::Ghost,
        Size::Regular,
    )
    .on_press(send(FindMsg::AllToggled(false)));
    let undo = button_on(
        t,
        Surface::Raised,
        "Undo last replace",
        Variant::Secondary,
        Size::Regular,
    )
    .on_press_maybe(find.undo.is_some().then(|| send(FindMsg::UndoReplace)));
    row![replace, all, none, undo]
        .spacing(SPACE_MD)
        .align_y(Alignment::Center)
        .into()
}

fn results<'a>(
    state: &'a AppState,
    t: &'static Tokens,
    find: &'a FindState,
) -> Element<'a, Message> {
    let summary = status_line(find);
    let mut list = column![].spacing(2);
    let mut last: Option<&Target> = None;
    for (index, hit) in find.hits.iter().enumerate() {
        if last != Some(&hit.slot.target) {
            list = list.push(group_header(state, t, hit));
            last = Some(&hit.slot.target);
        }
        list = list.push(hit_row(t, find, index, hit));
    }
    column![
        text(summary).size(TEXT_SM).color(t.on_raised.text_muted),
        scroll::vertical(t, list).height(Length::Fill)
    ]
    .spacing(SPACE_MD)
    .height(Length::Fill)
    .into()
}

fn status_line(find: &FindState) -> String {
    if let Some(message) = &find.message {
        return message.clone();
    }
    if find.query.pattern.is_empty() {
        return "Type to search names, URLs, params, headers, bodies and scripts. Credentials are never searched.".to_owned();
    }
    let count = find.hits.len();
    let more = if find.truncated {
        format!(" (showing the first {count}; narrow the search)")
    } else {
        String::new()
    };
    format!("{count} match{}{more}", if count == 1 { "" } else { "es" })
}

fn target_name(state: &AppState, hit: &Hit) -> String {
    match &hit.slot.target {
        Target::Collection(id) => state
            .collections
            .iter()
            .find(|c| &c.id == id)
            .map_or_else(String::new, |c| format!("{} (collection)", c.name)),
        Target::Group(id) => state
            .groups
            .iter()
            .find(|g| &g.id == id)
            .map_or_else(String::new, |g| format!("{} (folder)", g.name)),
        Target::Request(id) => state
            .requests
            .get(&hit.collection_id)
            .and_then(|list| list.iter().find(|r| &r.id == id))
            .map_or_else(String::new, |r| {
                let collection = state
                    .collections
                    .iter()
                    .find(|c| c.id == hit.collection_id)
                    .map_or("", |c| c.name.as_str());
                format!("{collection} / {}", r.name)
            }),
    }
}

fn group_header<'a>(state: &'a AppState, t: &'static Tokens, hit: &Hit) -> Element<'a, Message> {
    container(
        text(target_name(state, hit))
            .size(TEXT_MD)
            .font(UI_FONT_MEDIUM)
            .color(t.text),
    )
    .padding([SPACE_MD, 0.0])
    .into()
}

fn field_label(field: Field) -> String {
    let part = |part: Part| match part {
        Part::Key => "key",
        Part::Value => "value",
        Part::Description => "description",
    };
    match field {
        Field::Name => "Name".to_owned(),
        Field::Url => "URL".to_owned(),
        Field::Body => "Body".to_owned(),
        Field::GraphqlVariables => "GraphQL variables".to_owned(),
        Field::PreRequestScript => "Pre-request script".to_owned(),
        Field::TestScript => "Test script".to_owned(),
        Field::Param(index, p) => format!("Param {} {}", index + 1, part(p)),
        Field::Header(index, p) => format!("Header {} {}", index + 1, part(p)),
        Field::PathVariable(index, p) => format!("Path variable {} {}", index + 1, part(p)),
    }
}

fn hit_row<'a>(
    t: &'static Tokens,
    find: &'a FindState,
    index: usize,
    hit: &'a Hit,
) -> Element<'a, Message> {
    let check = checkbox(find.checked.get(index).copied().unwrap_or(false))
        .on_toggle(move |_| send(FindMsg::HitToggled(index)))
        .size(CHECK)
        .style(move |_, status| checkbox_style(t, status));
    let (before, matched, after) = split(hit);
    let snippet = row![
        text(before).size(TEXT_SM).color(t.on_raised.text_muted),
        text(matched)
            .size(TEXT_SM)
            .font(UI_FONT_MEDIUM)
            .color(t.accent),
        text(after).size(TEXT_SM).color(t.on_raised.text_muted),
    ];
    let place = if hit.matches > 1 {
        format!(
            "{} · line {} · {} matches",
            field_label(hit.slot.field),
            hit.line,
            hit.matches
        )
    } else {
        format!("{} · line {}", field_label(hit.slot.field), hit.line)
    };
    row![
        check,
        container(text(place).size(TEXT_SM).color(t.on_raised.text_muted)).width(240),
        snippet
    ]
    .spacing(SPACE_MD)
    .align_y(Alignment::Center)
    .into()
}

fn split(hit: &Hit) -> (String, String, String) {
    let snippet = hit.snippet.as_str();
    (
        snippet[..hit.range.start].to_owned(),
        snippet[hit.range.clone()].to_owned(),
        snippet[hit.range.end..].to_owned(),
    )
}
