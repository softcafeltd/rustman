//! What the capture proxy recorded, saved as a HAR file.

use std::sync::Arc;

use iced::Task;
use rustman_core::capture::Capture;
use rustman_formats::har;

use super::{save_text, save_without_secrets};
use crate::app::AppState;
use crate::message::{ImportMsg, Message};
use crate::services::import::ExportOptions;

const FILE_NAME: &str = "rustman-capture.har";
const TITLE: &str = "Export Captures";

pub(in crate::app::update) fn write(
    captures: Vec<Arc<Capture>>,
    include_secrets: bool,
) -> Task<Message> {
    Task::perform(text_of(captures, include_secrets), move |text| {
        Message::Import(ImportMsg::CapturesExported {
            text,
            include_secrets,
        })
    })
}

async fn text_of(captures: Vec<Arc<Capture>>, include_secrets: bool) -> String {
    let mut readable = Vec::with_capacity(captures.len());
    for capture in &captures {
        readable.push(rustman_http::decoded_capture(capture).await);
    }
    har::export(&readable, ExportOptions { include_secrets })
}

pub(super) fn save(state: &mut AppState, text: String, include_secrets: bool) -> Task<Message> {
    if include_secrets {
        return save_text(FILE_NAME.to_owned(), TITLE, text);
    }
    save_without_secrets(state, &[], FILE_NAME.to_owned(), TITLE, text)
}
