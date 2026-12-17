use iced::widget::{column, container, pick_list, row, text, text_input};
use iced::{Alignment, Element, Length};

use crate::app::AppState;
use crate::message::{BulkMsg, Message, SidebarMsg};
use crate::ui::components::button::{Size, Variant, button_on};
use crate::ui::components::{Surface, field};
use crate::ui::styles;
use crate::ui::theme::{SPACE_LG, SPACE_MD, SPACE_XS, TEXT_SM, Tokens};

#[derive(Debug, Clone, PartialEq, Eq)]
struct Destination {
    parent_id: String,
    parent_is_collection: bool,
    label: String,
}

impl std::fmt::Display for Destination {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

fn send(msg: BulkMsg) -> Message {
    Message::Sidebar(SidebarMsg::Bulk(msg))
}

fn destinations(state: &AppState) -> Vec<Destination> {
    let mut out = Vec::new();
    for collection in &state.collections {
        out.push(Destination {
            parent_id: collection.id.clone(),
            parent_is_collection: true,
            label: collection.name.clone(),
        });
        let mut folders: Vec<(String, Destination)> = state
            .groups
            .iter()
            .filter(|group| {
                crate::app::tree::root_collection_of(&state.groups, &group.id).as_deref()
                    == Some(collection.id.as_str())
            })
            .map(|group| {
                (
                    path_of(state, &group.id),
                    Destination {
                        parent_id: group.id.clone(),
                        parent_is_collection: false,
                        label: String::new(),
                    },
                )
            })
            .collect();
        folders.sort_by(|a, b| a.0.cmp(&b.0));
        out.extend(folders.into_iter().map(|(path, mut destination)| {
            destination.label = format!("{} / {path}", collection.name);
            destination
        }));
    }
    out
}

fn path_of(state: &AppState, group_id: &str) -> String {
    let mut names = Vec::new();
    let mut current = state.groups.iter().find(|group| group.id == group_id);
    for _ in 0..=state.groups.len() {
        let Some(group) = current else { break };
        names.push(group.name.as_str());
        if group.parent_is_collection {
            break;
        }
        current = state.groups.iter().find(|g| g.id == group.parent_id);
    }
    names.reverse();
    names.join(" / ")
}

pub fn bar<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    let count = state.sidebar.selection.len();
    if count == 0 {
        return column![].into();
    }
    let button = |label: &'static str, variant: Variant, msg: BulkMsg| {
        button_on(t, Surface::Raised, label, variant, Size::Compact).on_press(send(msg))
    };
    let title = row![
        text(format!("{count} selected"))
            .size(TEXT_SM)
            .color(t.text),
        iced::widget::Space::new().width(Length::Fill),
        button("Clear", Variant::Ghost, BulkMsg::Cleared),
    ]
    .align_y(Alignment::Center);
    let actions = row![
        button("Delete", Variant::Danger, BulkMsg::Delete),
        button("Duplicate", Variant::Secondary, BulkMsg::Duplicate),
        button("Run", Variant::Secondary, BulkMsg::Run),
        button("Export", Variant::Secondary, BulkMsg::Export),
        button("Inherit auth", Variant::Secondary, BulkMsg::InheritAuth),
    ]
    .spacing(SPACE_XS)
    .wrap();
    let destination = pick_list(destinations(state), None::<Destination>, |chosen| {
        send(BulkMsg::MoveTo {
            parent_id: chosen.parent_id,
            parent_is_collection: chosen.parent_is_collection,
        })
    })
    .placeholder("Move to…")
    .text_size(TEXT_SM)
    .padding([4, 8])
    .width(Length::Fill)
    .style(styles::pick_list);
    let input = |placeholder: &'static str, value: &'a str, on_input: fn(String) -> BulkMsg| {
        text_input(placeholder, value)
            .on_input(move |text| send(on_input(text)))
            .size(TEXT_SM)
            .padding([SPACE_XS, SPACE_MD])
            .width(Length::FillPortion(1))
            .style(move |_: &iced::Theme, s| field::field_on(t, s, Surface::Raised))
    };
    let header = row![
        input(
            "Header",
            &state.sidebar.bulk_header_name,
            BulkMsg::HeaderNameChanged
        ),
        input(
            "Value",
            &state.sidebar.bulk_header_value,
            BulkMsg::HeaderValueChanged
        ),
    ]
    .spacing(SPACE_XS);
    let header_actions = row![
        button("Set header", Variant::Secondary, BulkMsg::SetHeader),
        button("Remove header", Variant::Ghost, BulkMsg::RemoveHeader),
    ]
    .spacing(SPACE_XS);
    container(column![title, actions, destination, header, header_actions].spacing(SPACE_XS))
        .padding([SPACE_XS, SPACE_LG])
        .into()
}
