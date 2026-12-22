mod auth_dialog;
mod bulk;
mod delete;
mod environments;
mod folder_dialog;
pub(in crate::app::update) mod history;
mod script_help;
mod scripts_dialog;
mod tree;
mod variables_dialog;

use iced::Task;
use rustman_core::store::HistoryStore;

use crate::app::AppState;
use crate::message::{GitMsg, Message, SidebarMsg, SidebarPanel};

pub(in crate::app) use tree::finish_rename;
pub(super) use tree::{NEW_COLLECTION, add_request, new_collection};

pub(super) fn handle(state: &mut AppState, msg: SidebarMsg) -> Task<Message> {
    match msg {
        SidebarMsg::ToggleCollapsed => state.sidebar.collapsed = !state.sidebar.collapsed,
        SidebarMsg::PanelSelected(panel) => return select_panel(state, panel),
        SidebarMsg::Bulk(msg) => return bulk::handle(state, msg),
        SidebarMsg::HistoryEntryOpened(id) => return history::open(state, id),
        SidebarMsg::HistoryRequestLoaded(result) => return history::loaded(state, result),
        SidebarMsg::HistoryFilterChanged(text) => state.sidebar.history_filter = text,
        SidebarMsg::TreeFilterChanged(text) => {
            state.sidebar.tree_filter = text;
            state.sidebar.drag = None;
        }
        SidebarMsg::HistoryEntryDeleted(id) => history::delete(state, id),
        SidebarMsg::HistoryEntrySaveAsked(id) => {
            state.sidebar.history_save_pending = Some(id.clone());
            return history::open(state, id);
        }
        SidebarMsg::FolderDialog(msg) => return folder_dialog::handle(state, msg),
        SidebarMsg::VariablesDialog(msg) => return variables_dialog::handle(state, msg),
        SidebarMsg::AuthDialog(msg) => return auth_dialog::handle(state, msg),
        SidebarMsg::ScriptsDialog(msg) => return scripts_dialog::handle(state, msg),
        SidebarMsg::ScriptHelp(msg) => return script_help::handle(state, msg),
        SidebarMsg::ClearHistory => {
            state.history.clear();
            if let Some(store) = &state.store {
                store.write_with(HistoryStore::clear_history, |e| {
                    Message::App(crate::message::AppMsg::StoreFailed(e))
                });
            }
        }
        SidebarMsg::DeleteAsked(_)
        | SidebarMsg::DeleteConfirmed
        | SidebarMsg::DeleteCancelled
        | SidebarMsg::DeleteRequest { .. }
        | SidebarMsg::DeleteFlow(_)
        | SidebarMsg::EnvironmentDeleted(_)
        | SidebarMsg::UndoDelete
        | SidebarMsg::UndoExpired(_) => return delete::handle(state, msg),
        SidebarMsg::EnvironmentSelected(_)
        | SidebarMsg::EnvironmentCreated
        | SidebarMsg::EnvironmentToggleEdit(_)
        | SidebarMsg::EnvironmentVarAdded(_)
        | SidebarMsg::EnvironmentVarKeyChanged(..)
        | SidebarMsg::EnvironmentVarValueChanged(..)
        | SidebarMsg::EnvironmentVarRemoved(..)
        | SidebarMsg::EnvironmentVarEnabledToggled(..)
        | SidebarMsg::EnvironmentVarSecretToggled(..)
        | SidebarMsg::EnvironmentVarRevealToggled(..)
        | SidebarMsg::EnvironmentDuplicated(_)
        | SidebarMsg::EnvironmentProtectedToggled(_)
        | SidebarMsg::EnvironmentColorChosen(..)
        | SidebarMsg::EnvironmentAllowedHostsChanged(..) => environments::handle(state, msg),
        tree_msg => return tree::handle(state, tree_msg),
    }
    Task::none()
}

/// Selecting the open panel again collapses the sidebar.
fn select_panel(state: &mut AppState, panel: SidebarPanel) -> Task<Message> {
    if state.sidebar.panel == panel && !state.sidebar.collapsed {
        state.sidebar.collapsed = true;
        return Task::none();
    }
    let refresh_git = panel == SidebarPanel::Git;
    state.sidebar.panel = panel;
    state.sidebar.collapsed = false;
    if refresh_git {
        Task::done(Message::Git(GitMsg::Refresh))
    } else {
        Task::none()
    }
}

#[cfg(test)]
pub(in crate::app::update) mod open_bench;
