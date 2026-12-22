//! What the proxy changes in calls: the rules, and the one being edited.

use iced::widget::{Space, checkbox, column, container, pick_list, row, text, text_input};
use iced::{Alignment, Element, Length};
use rustman_core::capture::{MessageSide, ProxyRule, RuleAction};

use crate::app::AppState;
use crate::message::{CaptureMsg, Message, RulesMsg};
use crate::state::capture::rules::{ActionKind, RuleField, RuleForm, matched_calls};
use crate::ui::components::button::{Size, Variant, button, button_with_icon};
use crate::ui::components::icon_button::{IconSize, icon_button};
use crate::ui::components::kv_table::checkbox_style;
use crate::ui::components::{field, scroll, tooltip};
use crate::ui::icons;
use crate::ui::styles;
use crate::ui::theme::{
    ICON_MD, LINE_SM, MONO, ROW_HEIGHT, SPACE_LG, SPACE_MD, SPACE_XS, TEXT_CAPTION, TEXT_SM,
    Tokens, line,
};

const LABEL_WIDTH: f32 = 56.0;
const METHOD_WIDTH: f32 = 88.0;
const NUMBER_WIDTH: f32 = 80.0;
const KIND_WIDTH: f32 = 200.0;
const TEXT_WIDTH: f32 = 300.0;
const ROWS_SHOWN: f32 = 6.0;

fn send(msg: RulesMsg) -> Message {
    Message::Capture(CaptureMsg::Rules(msg))
}

pub fn view<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    let content = match &state.capture.rule_form {
        Some(form) => editor(state, t, form),
        None => list(state, t),
    };
    container(content)
        .padding([SPACE_MD, SPACE_LG])
        .width(Length::Fill)
        .into()
}

fn list<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    let rules = &state.capture.rules;
    let add = button_with_icon(
        t,
        icons::plus(),
        "Add rule",
        Variant::Secondary,
        Size::Compact,
    )
    .on_press(send(RulesMsg::Added));
    if rules.is_empty() {
        let about = "Rules change calls on their way: pause them to edit, send them to another server, answer from a file or a mock, change headers, or add a delay. HTTPS calls are only changed on hosts that are decrypted.";
        return column![muted(t, about), add].spacing(SPACE_MD).into();
    }
    let rows = rules
        .iter()
        .enumerate()
        .map(|(place, rule)| rule_row(state, t, place, rule));
    let shown = (rules.len() as f32).min(ROWS_SHOWN) * ROW_HEIGHT;
    column![
        container(scroll::vertical(t, column(rows)).width(Length::Fill)).height(shown),
        row![
            add,
            muted(t, "Rules apply in this order. The first one that says where a call is answered decides.")
        ]
        .spacing(SPACE_MD)
        .align_y(Alignment::Center),
    ]
    .spacing(SPACE_MD)
    .into()
}

fn rule_row<'a>(
    state: &'a AppState,
    t: &'static Tokens,
    place: usize,
    rule: &'a ProxyRule,
) -> Element<'a, Message> {
    let id = || rule.id.clone();
    let color = if rule.enabled { t.text } else { t.text_subtle };
    let action = |icon, label, message: Option<RulesMsg>| {
        tooltip::tooltip(
            t,
            icon_button(t, icon, IconSize::Small).on_press_maybe(message.map(send)),
            label,
            None,
        )
    };
    row![
        checkbox(rule.enabled)
            .on_toggle(move |_| send(RulesMsg::EnabledToggled(id())))
            .size(ICON_MD)
            .style(move |_: &iced::Theme, s| checkbox_style(t, s)),
        text(matched_calls(&rule.calls))
            .size(TEXT_SM)
            .font(MONO)
            .color(color)
            .wrapping(text::Wrapping::None)
            .width(Length::FillPortion(2)),
        text(described(state, &rule.action))
            .size(TEXT_SM)
            .color(color)
            .wrapping(text::Wrapping::None)
            .width(Length::FillPortion(3)),
        action(
            icons::arrow_up(),
            "Apply earlier",
            (place > 0).then(|| RulesMsg::MovedUp(id()))
        ),
        action(icons::edit(), "Edit", Some(RulesMsg::Edited(id()))),
        action(icons::trash(), "Delete", Some(RulesMsg::Deleted(id()))),
    ]
    .spacing(SPACE_MD)
    .height(ROW_HEIGHT)
    .align_y(Alignment::Center)
    .into()
}

fn described(state: &AppState, action: &RuleAction) -> String {
    let of = |side: &MessageSide| match side {
        MessageSide::Request => "request",
        MessageSide::Response => "response",
    };
    match action {
        RuleAction::Breakpoint {
            request: true,
            response: true,
        } => "Pause the request and the response".to_owned(),
        RuleAction::Breakpoint { response: true, .. } => "Pause the response".to_owned(),
        RuleAction::Breakpoint { .. } => "Pause the request".to_owned(),
        RuleAction::MapRemote { to } => format!("Send to {to}"),
        RuleAction::MapFile { path, status } => format!("Answer {status} from {path}"),
        RuleAction::MapMock { collection_id } => state
            .collections
            .iter()
            .find(|collection| collection.id == *collection_id)
            .map_or_else(
                || "Answer from a mock whose collection is gone".to_owned(),
                |collection| format!("Answer from the mock of {}", collection.name),
            ),
        RuleAction::SetHeader { side, name, .. } => {
            format!("Set the header {name} of the {}", of(side))
        }
        RuleAction::RemoveHeader { side, name } => {
            format!("Remove the header {name} from the {}", of(side))
        }
        RuleAction::Delay { ms } => format!("Delay by {ms} ms"),
    }
}

fn muted<'a>(t: &'static Tokens, content: &'static str) -> Element<'a, Message> {
    text(content)
        .size(TEXT_CAPTION)
        .line_height(line(LINE_SM))
        .color(t.text_muted)
        .into()
}

fn editor<'a>(state: &'a AppState, t: &'static Tokens, form: &'a RuleForm) -> Element<'a, Message> {
    let input = |placeholder: &'static str, value: &'a str, field_of: RuleField, width: f32| {
        text_input(placeholder, value)
            .on_input(move |text| send(RulesMsg::FieldEdited(field_of, text)))
            .on_submit(send(RulesMsg::Saved))
            .size(TEXT_SM)
            .padding([SPACE_XS, SPACE_MD])
            .width(width)
            .style(move |_: &iced::Theme, s| field::field(t, s))
    };
    let label = |content: &'static str| {
        text(content)
            .size(TEXT_SM)
            .color(t.text_muted)
            .width(LABEL_WIDTH)
    };
    let calls = row![
        label("Calls"),
        input(
            "Any method",
            &form.calls.method,
            RuleField::Method,
            METHOD_WIDTH + SPACE_LG
        ),
        input("Any host", &form.calls.hosts, RuleField::Hosts, TEXT_WIDTH),
        input(
            "Any path, such as /v1/*",
            &form.calls.path,
            RuleField::Path,
            TEXT_WIDTH
        ),
    ]
    .spacing(SPACE_MD)
    .align_y(Alignment::Center);
    let kind = pick_list(&ActionKind::ALL[..], Some(form.kind), |kind| {
        send(RulesMsg::KindSelected(kind))
    })
    .text_size(TEXT_SM)
    .padding([SPACE_XS, SPACE_MD])
    .width(KIND_WIDTH)
    .style(styles::pick_list);
    let side = || {
        pick_list(
            [Side(MessageSide::Request), Side(MessageSide::Response)],
            Some(Side(form.side)),
            |side| send(RulesMsg::SideSelected(side.0)),
        )
        .text_size(TEXT_SM)
        .padding([SPACE_XS, SPACE_MD])
        .style(styles::pick_list)
    };
    let pause = |name: &'static str, is_on: bool, side: MessageSide| {
        checkbox(is_on)
            .label(name)
            .on_toggle(move |_| send(RulesMsg::PauseToggled(side)))
            .size(ICON_MD)
            .text_size(TEXT_SM)
            .style(move |_: &iced::Theme, s| checkbox_style(t, s))
    };
    let details = match form.kind {
        ActionKind::Breakpoint => row![
            pause("Request", form.pauses_request, MessageSide::Request),
            pause("Response", form.pauses_response, MessageSide::Response),
        ],
        ActionKind::MapRemote => row![input(
            "http://localhost:3000",
            &form.address,
            RuleField::Address,
            TEXT_WIDTH
        )],
        ActionKind::MapFile => row![
            input("File", &form.file, RuleField::File, TEXT_WIDTH),
            button(t, "Choose…", Variant::Secondary, Size::Compact)
                .on_press(send(RulesMsg::FilePicked)),
            text("Status").size(TEXT_SM).color(t.text_muted),
            input("200", &form.status, RuleField::Status, NUMBER_WIDTH),
        ],
        ActionKind::MapMock => row![collections(state, form)],
        ActionKind::SetHeader => row![
            side(),
            input(
                "Name",
                &form.header_name,
                RuleField::HeaderName,
                TEXT_WIDTH / 2.0
            ),
            input(
                "Value",
                &form.header_value,
                RuleField::HeaderValue,
                TEXT_WIDTH
            ),
        ],
        ActionKind::RemoveHeader => row![
            side(),
            input(
                "Name",
                &form.header_name,
                RuleField::HeaderName,
                TEXT_WIDTH / 2.0
            ),
        ],
        ActionKind::Delay => row![
            input("1000", &form.delay_ms, RuleField::DelayMs, NUMBER_WIDTH),
            text("ms").size(TEXT_SM).color(t.text_muted),
        ],
    };
    let hint = match form.kind {
        ActionKind::MapRemote => Some(
            "Keeps the call's path, unless the address has one. A * in the address stands for what the first * of the path above matched.",
        ),
        ActionKind::Breakpoint => {
            Some("A call nobody decides about goes on unchanged after 60 seconds.")
        }
        ActionKind::MapMock => {
            Some("Uses the collection's saved examples and API spec. Its mock needn't be running.")
        }
        _ => None,
    };
    let save_label = if form.id.is_some() {
        "Save rule"
    } else {
        "Add rule"
    };
    let problem = form
        .problem
        .as_deref()
        .map(|problem| text(problem).size(TEXT_SM).color(t.status.error));
    column![
        calls,
        row![
            label("Do"),
            kind,
            details.spacing(SPACE_MD).align_y(Alignment::Center)
        ]
        .spacing(SPACE_MD)
        .align_y(Alignment::Center),
    ]
    .push(hint.map(|hint| row![Space::new().width(LABEL_WIDTH + SPACE_MD), muted(t, hint)]))
    .push(
        row![
            Space::new().width(LABEL_WIDTH),
            button(t, save_label, Variant::Primary, Size::Compact).on_press(send(RulesMsg::Saved)),
            button(t, "Cancel", Variant::Ghost, Size::Compact).on_press(send(RulesMsg::FormClosed)),
        ]
        .push(problem)
        .spacing(SPACE_MD)
        .align_y(Alignment::Center),
    )
    .spacing(SPACE_MD)
    .into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Side(MessageSide);

impl std::fmt::Display for Side {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self.0 {
            MessageSide::Request => "Request",
            MessageSide::Response => "Response",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CollectionChoice {
    id: String,
    name: String,
}

impl std::fmt::Display for CollectionChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name)
    }
}

fn collections<'a>(state: &'a AppState, form: &RuleForm) -> Element<'a, Message> {
    let choices: Vec<CollectionChoice> = state
        .collections
        .iter()
        .map(|collection| CollectionChoice {
            id: collection.id.clone(),
            name: collection.name.clone(),
        })
        .collect();
    let chosen = choices
        .iter()
        .find(|choice| Some(&choice.id) == form.collection_id.as_ref())
        .cloned();
    pick_list(choices, chosen, |choice| {
        send(RulesMsg::MockSelected(choice.id))
    })
    .placeholder("Collection")
    .text_size(TEXT_SM)
    .padding([SPACE_XS, SPACE_MD])
    .width(TEXT_WIDTH)
    .style(styles::pick_list)
    .into()
}
