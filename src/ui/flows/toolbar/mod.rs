use std::fmt;

use iced::widget::{container, pick_list, row, text, text_input};
use iced::{Alignment, Element, Length, Padding};
use rustman_core::flow::Flow;

use crate::app::AppState;
use crate::message::{FlowEdit, FlowMsg, FlowRunMsg, Message, ViewChange};
use crate::state::flows::{FlowEditor, NodeChoice};
use crate::ui::components::button::{Size, Variant, button};
use crate::ui::components::icon_button::{IconSize, icon_button};
use crate::ui::components::{field, tooltip};
use crate::ui::icons;
use crate::ui::settings::switch;
use crate::ui::styles;
use crate::ui::theme::{SPACE_LG, SPACE_MD, SPACE_XS, TEXT_MD, TEXT_SM, Tokens, UI_FONT_MEDIUM};

const NAME_WIDTH: f32 = 160.0;
const ADD_WIDTH: f32 = 130.0;
const ENV_WIDTH: f32 = 140.0;

pub(super) fn send(msg: FlowRunMsg) -> Message {
    Message::Flows(FlowMsg::Run(msg))
}

pub(super) fn edit(edit: FlowEdit) -> Message {
    Message::Flows(FlowMsg::Edited(edit))
}

pub(super) fn view<'a>(
    state: &'a AppState,
    t: &'static Tokens,
    flow: &'a Flow,
    editor: &'a FlowEditor,
) -> Element<'a, Message> {
    let name = text_input("Name", &flow.name)
        .on_input(|name| edit(FlowEdit::Named(name)))
        .size(TEXT_MD)
        .font(UI_FONT_MEDIUM)
        .padding([SPACE_XS, SPACE_MD])
        .width(NAME_WIDTH)
        .style(move |_, status| field::field(t, status));
    let add = pick_list(&NodeChoice::ALL[..], None::<NodeChoice>, |choice| {
        edit(FlowEdit::NodeAdded(choice))
    })
    .placeholder("Add node")
    .text_size(TEXT_SM)
    .padding([SPACE_XS, SPACE_MD])
    .width(ADD_WIDTH)
    .style(styles::pick_list);
    let close =
        icon_button(t, icons::close(), IconSize::Medium).on_press(Message::Flows(FlowMsg::Closed));
    let close = tooltip::tooltip(t, close, "Back to the request", Some("Esc".to_owned()));
    let tools = row![name, add, zoom(t, editor)]
        .spacing(SPACE_MD)
        .align_y(Alignment::Center);
    let runs = row![
        environment(state, editor),
        keep(t, editor),
        runner(t, editor)
    ]
    .spacing(SPACE_MD)
    .align_y(Alignment::Center);
    let controls = row![tools]
        .push(
            (!flow.nodes.is_empty())
                .then(|| problems(t, editor))
                .flatten(),
        )
        .push(runs)
        .spacing(SPACE_LG)
        .align_y(Alignment::Center)
        .wrap()
        .vertical_spacing(SPACE_XS);
    container(
        row![container(controls).width(Length::Fill), close]
            .spacing(SPACE_MD)
            .align_y(Alignment::Start),
    )
    .padding(Padding {
        top: SPACE_XS,
        right: SPACE_MD,
        bottom: SPACE_XS,
        left: SPACE_LG,
    })
    .into()
}

fn zoom<'a>(t: &'static Tokens, editor: &FlowEditor) -> Element<'a, Message> {
    let change = |label: &'static str, change: ViewChange| {
        button(t, label, Variant::Ghost, Size::Compact)
            .on_press(Message::Flows(FlowMsg::View(change)))
    };
    row![
        tooltip::tooltip(t, change("−", ViewChange::ZoomedOut), "Zoom out", None),
        text(format!("{:.0} %", editor.viewport.zoom * 100.0))
            .size(TEXT_SM)
            .color(t.text_muted),
        tooltip::tooltip(t, change("+", ViewChange::ZoomedIn), "Zoom in", None),
        tooltip::tooltip(
            t,
            change("Fit", ViewChange::Fitted),
            "Show the whole flow",
            None
        ),
    ]
    .align_y(Alignment::Center)
    .into()
}

fn problems<'a>(t: &'static Tokens, editor: &FlowEditor) -> Option<Element<'a, Message>> {
    let label = match editor.problems.len() {
        0 => return None,
        1 => "1 problem".to_owned(),
        count => format!("{count} problems"),
    };
    let color = if editor.has_errors() {
        t.status.error
    } else {
        t.status.warning
    };
    let content = row![
        icons::alert_triangle().size(TEXT_SM).color(color),
        text(label).size(TEXT_SM).color(color),
    ]
    .spacing(SPACE_XS)
    .align_y(Alignment::Center);
    Some(
        iced::widget::button(container(content).center_y(Length::Fill))
            .on_press(Message::Flows(FlowMsg::NodeSelected(None)))
            .height(Size::Compact.height())
            .padding([0.0, SPACE_MD])
            .style(move |_, status| crate::ui::components::button::style(t, Variant::Ghost, status))
            .into(),
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct EnvChoice {
    id: String,
    name: String,
}

impl fmt::Display for EnvChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

fn environment<'a>(state: &'a AppState, editor: &FlowEditor) -> Element<'a, Message> {
    let none = EnvChoice {
        id: String::new(),
        name: "No environment".to_owned(),
    };
    let environments = state.environments.iter().map(|env| EnvChoice {
        id: env.id.clone(),
        name: env.name.clone(),
    });
    let choices: Vec<EnvChoice> = std::iter::once(none.clone()).chain(environments).collect();
    let chosen = choices
        .iter()
        .find(|choice| editor.options.env_id.as_ref() == Some(&choice.id))
        .cloned()
        .unwrap_or(none);
    pick_list(choices, Some(chosen), |choice| {
        send(FlowRunMsg::EnvironmentChosen(choice.id))
    })
    .text_size(TEXT_SM)
    .padding([SPACE_XS, SPACE_MD])
    .width(ENV_WIDTH)
    .style(styles::pick_list)
    .into()
}

fn keep<'a>(t: &'static Tokens, editor: &FlowEditor) -> Element<'a, Message> {
    row![
        text("Keep variable changes")
            .size(TEXT_SM)
            .color(t.text_muted),
        switch(
            t,
            editor.options.keep_changes,
            send(FlowRunMsg::KeepChangesToggled)
        ),
    ]
    .spacing(SPACE_XS)
    .align_y(Alignment::Center)
    .into()
}

fn runner<'a>(t: &'static Tokens, editor: &FlowEditor) -> Element<'a, Message> {
    if editor.run.is_running() {
        return button(t, "Stop", Variant::Secondary, Size::Compact)
            .on_press(send(FlowRunMsg::Stopped))
            .into();
    }
    let run = button(t, "Run", Variant::Primary, Size::Compact)
        .on_press_maybe((!editor.has_errors()).then(|| send(FlowRunMsg::Started)));
    let shortcut = tooltip::shortcut("Enter");
    tooltip::tooltip(t, run, "Run the flow", Some(shortcut))
}
