use iced::Element;

use crate::message::{
    AuthDialogMsg, FolderDialogMsg, ImportMsg, LoadMsg, Message, RequestMsg, RunnerMsg,
    ScriptsDialogMsg, SidebarMsg, VariablesDialogMsg,
};
use crate::state::sidebar::{AuthTarget, DeleteTarget, RenameTarget};
use crate::ui::components::menu::{self, Entry, Item};
use crate::ui::components::tooltip::shortcut;
use crate::ui::icons;
use crate::ui::theme::{Tokens, UI_FONT};

use super::model::{Row, RowKind};
use rustman_core::domain::protocol::Protocol;

/// The protocols besides HTTP that a new request can be made for.
const OTHER_PROTOCOLS: [Protocol; 4] = [
    Protocol::WebSocket,
    Protocol::SocketIo,
    Protocol::Mqtt,
    Protocol::Grpc,
];

const ROW_MENU_WIDTH: f32 = 220.0;
const NEW_MENU_WIDTH: f32 = 320.0;

/// The actions of one tree row, shown under its "…" button.
pub fn row_menu(t: &'static Tokens, row: &Row) -> Element<'static, Message> {
    let side = Message::Sidebar;
    let id = row.id.clone();
    let mut entries: Vec<Entry<'static, Message>> = Vec::new();
    let delete = |msg: SidebarMsg| -> Entry<'static, Message> {
        Item::new("Delete", side(msg))
            .icon(icons::trash())
            .styled(t.on_raised.status.error, UI_FONT)
            .into()
    };
    match &row.kind {
        RowKind::Collection { .. } | RowKind::Folder { .. } => {
            let parent_is_collection = matches!(row.kind, RowKind::Collection { .. });
            entries.push(new_request(&id, parent_is_collection, Protocol::Http));
            entries.extend(
                OTHER_PROTOCOLS.map(|protocol| new_request(&id, parent_is_collection, protocol)),
            );
            entries.push(new_folder(id.clone(), parent_is_collection));
            if parent_is_collection {
                entries.push(
                    Item::new("New flow", side(SidebarMsg::NewFlowIn(id.clone())))
                        .icon(icons::network())
                        .into(),
                );
            }
            entries.push(Entry::Separator);
            let target = if parent_is_collection {
                RenameTarget::Collection { id: id.clone() }
            } else {
                RenameTarget::Group { id: id.clone() }
            };
            entries.push(rename(target));
            entries.push(
                Item::new(
                    "Duplicate",
                    side(if parent_is_collection {
                        SidebarMsg::DuplicateCollection(id.clone())
                    } else {
                        SidebarMsg::DuplicateFolder(id.clone())
                    }),
                )
                .icon(icons::copy())
                .into(),
            );
            let auth_target = if parent_is_collection {
                AuthTarget::Collection(id.clone())
            } else {
                AuthTarget::Group(id.clone())
            };
            entries.push(
                Item::new(
                    "Run…",
                    Message::Runner(RunnerMsg::Opened(auth_target.clone())),
                )
                .icon(icons::send())
                .into(),
            );
            entries.push(
                Item::new(
                    "Load test…",
                    Message::Load(LoadMsg::Opened(auth_target.clone())),
                )
                .icon(icons::send())
                .into(),
            );
            entries.push(
                Item::new(
                    "Scripts…",
                    side(SidebarMsg::ScriptsDialog(ScriptsDialogMsg::Opened(
                        auth_target.clone(),
                    ))),
                )
                .icon(icons::braces())
                .into(),
            );
            entries.push(
                Item::new(
                    "Auth…",
                    side(SidebarMsg::AuthDialog(AuthDialogMsg::Opened(auth_target))),
                )
                .icon(icons::lock())
                .into(),
            );
            if parent_is_collection {
                entries.push(
                    Item::new(
                        "Variables…",
                        side(SidebarMsg::VariablesDialog(VariablesDialogMsg::Opened(
                            id.clone(),
                        ))),
                    )
                    .icon(icons::braces())
                    .into(),
                );
                let has_spec = matches!(row.kind, RowKind::Collection { has_spec: true, .. });
                entries.push(
                    Item::new(
                        if has_spec {
                            "Replace API spec…"
                        } else {
                            "Attach API spec…"
                        },
                        Message::Import(ImportMsg::AttachSpec(id.clone())),
                    )
                    .icon(icons::file_plus())
                    .into(),
                );
                if has_spec {
                    entries.push(
                        Item::new(
                            "Detach API spec",
                            Message::Import(ImportMsg::DetachSpec(id.clone())),
                        )
                        .icon(icons::trash())
                        .into(),
                    );
                }
                entries.push(
                    Item::new(
                        "Export…",
                        Message::Import(ImportMsg::OpenExportDialog(id.clone())),
                    )
                    .icon(icons::export())
                    .into(),
                );
            }
            entries.push(Entry::Separator);
            entries.push(delete(SidebarMsg::DeleteAsked(if parent_is_collection {
                DeleteTarget::Collection(id)
            } else {
                DeleteTarget::Folder(id)
            })));
        }
        RowKind::Request { collection_id, .. } => {
            entries.push(
                Item::new(
                    "Duplicate",
                    side(SidebarMsg::CloneRequest {
                        id: id.clone(),
                        collection_id: collection_id.clone(),
                    }),
                )
                .icon(icons::copy())
                .into(),
            );
            entries.push(
                Item::new(
                    "Load test…",
                    Message::Load(LoadMsg::OpenedRequest(id.clone())),
                )
                .icon(icons::send())
                .into(),
            );
            entries.push(
                Item::new(
                    "Send in two environments…",
                    Message::Env(crate::message::EnvMsg::CompareOpenedFor(id.clone())),
                )
                .icon(icons::send())
                .into(),
            );
            entries.push(rename(RenameTarget::Request {
                id: id.clone(),
                collection_id: collection_id.clone(),
            }));
            entries.push(Entry::Separator);
            entries.push(delete(SidebarMsg::DeleteRequest {
                id,
                collection_id: collection_id.clone(),
            }));
        }
        RowKind::Flow => {
            entries.push(
                Item::new("Duplicate", side(SidebarMsg::DuplicateFlow(id.clone())))
                    .icon(icons::copy())
                    .into(),
            );
            entries.push(rename(RenameTarget::Flow { id: id.clone() }));
            entries.push(Entry::Separator);
            entries.push(delete(SidebarMsg::DeleteFlow(id)));
        }
        RowKind::Empty { .. } => {}
    }
    menu::panel(t, entries, ROW_MENU_WIDTH)
}

/// The sidebar header's "New" menu. "New folder" asks where the folder goes.
pub fn new_menu(t: &'static Tokens) -> Element<'static, Message> {
    let mut entries: Vec<Entry<'static, Message>> = vec![
        Item::new("New request", Message::Request(RequestMsg::NewTab))
            .icon(icons::file_plus())
            .shortcut(shortcut("T"))
            .into(),
    ];
    entries.extend(OTHER_PROTOCOLS.map(|protocol| {
        Item::new(
            new_request_label(protocol),
            Message::Request(RequestMsg::NewTabFor(protocol)),
        )
        .icon(new_request_icon(protocol))
        .into()
    }));
    entries.extend([
        Item::new(
            "New collection",
            Message::Sidebar(SidebarMsg::NewCollection),
        )
        .icon(icons::folder_plus())
        .into(),
        Item::new(
            "New folder",
            Message::Sidebar(SidebarMsg::FolderDialog(FolderDialogMsg::Opened)),
        )
        .icon(icons::folder())
        .into(),
        Entry::Separator,
        Item::new(
            "Import cURL / Postman / OpenAPI…",
            Message::Request(RequestMsg::OpenImportDialog),
        )
        .icon(icons::import())
        .shortcut(shortcut("I"))
        .into(),
        Item::new("Export…", Message::Import(ImportMsg::ExportAllCollections))
            .icon(icons::export())
            .into(),
    ]);
    menu::panel(t, entries, NEW_MENU_WIDTH)
}

fn new_request(
    parent_id: &str,
    parent_is_collection: bool,
    protocol: Protocol,
) -> Entry<'static, Message> {
    Item::new(
        new_request_label(protocol),
        Message::Sidebar(SidebarMsg::NewRequestIn {
            parent_id: parent_id.to_owned(),
            parent_is_collection,
            protocol,
        }),
    )
    .icon(new_request_icon(protocol))
    .into()
}

fn new_request_label(protocol: Protocol) -> String {
    if protocol.is_http() {
        "New request".to_owned()
    } else {
        format!("New {} request", protocol.name())
    }
}

fn new_request_icon(protocol: Protocol) -> iced::widget::Text<'static> {
    if protocol.is_http() {
        icons::file_plus()
    } else {
        icons::network()
    }
}

fn new_folder(parent_id: String, parent_is_collection: bool) -> Entry<'static, Message> {
    Item::new(
        "New folder",
        Message::Sidebar(SidebarMsg::NewGroupIn {
            parent_id,
            parent_is_collection,
        }),
    )
    .icon(icons::folder())
    .into()
}

fn rename(target: RenameTarget) -> Entry<'static, Message> {
    Item::new(
        "Rename",
        Message::Sidebar(SidebarMsg::RenameStarted(target)),
    )
    .icon(icons::edit())
    .into()
}
