use iced::Task;
use rustman_core::domain::grpc::GrpcSource;
use rustman_core::leaks::Leak;
use rustman_core::template::substitute;
use rustman_http::grpc::GrpcMethod;

use crate::app::{AppState, request_ops};
use crate::jobs::JobKind;
use crate::message::{AppMsg, GrpcMsg, Message, RequestMsg};
use crate::state::message_log::LogEntry;
use crate::state::tabs::RequestTabState;

use super::message_log::follow_end;

pub fn handle(state: &mut AppState, msg: GrpcMsg) -> Task<Message> {
    let tab = state.tabs.active_tab_mut();
    let options = &mut tab.protocol_options.grpc;
    match msg {
        GrpcMsg::SourceSelected(source) => {
            if options.source == source {
                return Task::none();
            }
            options.source = source;
            forget_methods(tab);
        }
        GrpcMsg::PickFiles => return pick_files(),
        GrpcMsg::FilesPicked(files) => {
            for file in files {
                if !options.files.contains(&file) {
                    options.files.push(file);
                }
            }
            tab.modified = true;
            return load(state);
        }
        GrpcMsg::FileRemoved(index) => {
            if index < options.files.len() {
                options.files.remove(index);
            }
            forget_methods(tab);
        }
        GrpcMsg::PickImportPath => return pick_folder(),
        GrpcMsg::ImportPathPicked(folder) => {
            if !options.import_paths.contains(&folder) {
                options.import_paths.push(folder);
            }
            tab.modified = true;
            let has_files = !tab.protocol_options.grpc.files.is_empty();
            return if has_files { load(state) } else { Task::none() };
        }
        GrpcMsg::ImportPathRemoved(index) => {
            if index < options.import_paths.len() {
                options.import_paths.remove(index);
            }
            forget_methods(tab);
        }
        GrpcMsg::MethodTyped(typed) => options.method = typed,
        GrpcMsg::MethodPicked(path) => {
            options.method = path;
            tab.modified = true;
            if tab.grpc.is_untouched(&tab.body_editor.content()) {
                return fill_example(tab);
            }
        }
        GrpcMsg::FillExample => {
            tab.modified = true;
            return fill_example(tab);
        }
        GrpcMsg::SendMessage => return send_message(state),
        GrpcMsg::EndStream => {
            if let Some(stream) = &mut tab.stream {
                stream.outbox = None;
            }
            return Task::none();
        }
        GrpcMsg::Load => return load(state),
        GrpcMsg::Loaded {
            tab_id,
            generation,
            methods,
        } => {
            loaded(state, &tab_id, generation, methods);
            return Task::none();
        }
    }
    tab.modified = true;
    Task::none()
}

fn forget_methods(tab: &mut RequestTabState) {
    tab.jobs.cancel(JobKind::Describe);
    tab.grpc = crate::state::grpc::GrpcPanel::default();
}

fn fill_example(tab: &mut RequestTabState) -> Task<Message> {
    let path = &tab.protocol_options.grpc.method;
    let Some(method) = tab.grpc.method(path) else {
        return Task::none();
    };
    let example = method.template.clone();
    tab.replace_body_text(example)
        .map(|msg| Message::Request(RequestMsg::BodyEdited(msg)))
}

fn send_message(state: &mut AppState) -> Task<Message> {
    let tab = state.tabs.active_tab();
    let request = state.with_inherited_auth(tab, tab.to_request());
    let env = state.effective_env();
    let text = substitute(&request.body.text, env.as_ref());
    let leaks = state.leaks_in(&tab.id, &request);
    if let Some(leak) = leaks.iter().find(|leak| !tab.accepted_leaks.contains(leak)) {
        state.status_message = Some(format!("The message wasn't sent. {leak}"));
        return Task::none();
    }
    let Some(stream) = &mut state.tabs.active_tab_mut().stream else {
        return Task::none();
    };
    let Some(outbox) = &stream.outbox else {
        return Task::none();
    };
    match outbox.send(&text) {
        Ok(()) => {
            stream.log.push(LogEntry {
                at_ms: rustman_core::time::now_millis(),
                is_sent: true,
                label: "message".to_owned(),
                text: compact(text),
                note: String::new(),
            });
            follow_end(&stream.log)
        }
        Err(problem) => {
            state.status_message = Some(problem);
            Task::none()
        }
    }
}

/// `text` on one line, as received messages are, when it is JSON.
fn compact(text: String) -> String {
    serde_json::from_str::<serde_json::Value>(&text).map_or(text, |json| json.to_string())
}

/// Asks the server or reads the files for the methods there are.
fn load(state: &mut AppState) -> Task<Message> {
    let request = {
        let tab = state.tabs.active_tab();
        state.with_inherited_auth(tab, tab.to_request())
    };
    let env = state.effective_env();
    let options = request_ops::send_options(state.timeout_for(request.timeout_ms), None);
    let client = state.grpc();
    let tab = state.tabs.active_tab_mut();
    let client = match client {
        Ok(client) => client,
        Err(problem) => {
            tab.grpc.problem = Some(problem);
            return Task::none();
        }
    };
    let needs_address = tab.protocol_options.grpc.source == GrpcSource::Reflection;
    if needs_address && tab.url.trim().is_empty() {
        tab.grpc.problem = Some("Enter the server's address first.".to_owned());
        return Task::none();
    }
    if needs_address {
        let tab_id = tab.id.clone();
        let mut asked = request.clone();
        asked.body.text.clear();
        let leaks = state.leaks_in(&tab_id, &asked);
        let outside = leaks
            .iter()
            .find(|leak| matches!(leak, Leak::OutsideAllowedHosts { .. }));
        if let Some(leak) = outside {
            let problem = format!("The methods weren't asked for. {leak}");
            state.tabs.active_tab_mut().grpc.problem = Some(problem);
            return Task::none();
        }
    }
    let tab = state.tabs.active_tab_mut();
    tab.grpc.is_loading = true;
    tab.grpc.problem = None;
    let (generation, cancel) = tab.jobs.start(JobKind::Describe);
    let tab_id = tab.id.clone();
    Task::perform(
        async move {
            let resolved = request.resolve(env.as_ref());
            tokio::select! {
                biased;
                () = cancel.cancelled() => None,
                methods = client.methods(&resolved, &options) => Some(methods),
            }
        },
        move |methods| match methods {
            Some(methods) => Message::Grpc(GrpcMsg::Loaded {
                tab_id: tab_id.clone(),
                generation,
                methods,
            }),
            None => Message::App(AppMsg::Noop),
        },
    )
}

fn loaded(
    state: &mut AppState,
    tab_id: &str,
    generation: u64,
    methods: Result<Vec<GrpcMethod>, String>,
) {
    let Some(tab) = state.tabs.get_mut(tab_id) else {
        return;
    };
    if !tab.jobs.is_current(JobKind::Describe, generation) {
        return;
    }
    tab.grpc.is_loading = false;
    match methods {
        Ok(methods) => tab.grpc.methods = methods,
        Err(problem) => tab.grpc.problem = Some(problem),
    }
}

fn pick_files() -> Task<Message> {
    Task::perform(
        async {
            let files = rfd::AsyncFileDialog::new()
                .set_title("Choose the .proto files that describe the service")
                .add_filter("Protocol Buffers", &["proto"])
                .pick_files()
                .await?;
            let paths = files.iter().map(|file| file.path().display().to_string());
            Some(paths.collect())
        },
        |picked| match picked {
            Some(files) => Message::Grpc(GrpcMsg::FilesPicked(files)),
            None => Message::App(AppMsg::Noop),
        },
    )
}

fn pick_folder() -> Task<Message> {
    Task::perform(
        async {
            let folder = rfd::AsyncFileDialog::new()
                .set_title("Choose a folder that imports are looked up in")
                .pick_folder()
                .await?;
            Some(folder.path().display().to_string())
        },
        |picked| match picked {
            Some(folder) => Message::Grpc(GrpcMsg::ImportPathPicked(folder)),
            None => Message::App(AppMsg::Noop),
        },
    )
}

#[cfg(test)]
mod tests;
