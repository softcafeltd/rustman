use iced::widget::{column, container, row, text, text_input};
use iced::{Alignment, Element, Length};

use crate::app::AppState;
use crate::message::{CaptureMsg, Message};
use crate::state::capture::CaptureField;
use crate::ui::components::field;
use crate::ui::theme::{
    LINE_SM, SPACE_LG, SPACE_MD, SPACE_XS, TEXT_CAPTION, TEXT_SM, Tokens, line,
};

const LABEL_WIDTH: f32 = 120.0;
const FIELD_WIDTH: f32 = 420.0;

pub fn view<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    let settings = &state.capture.settings;
    container(
        column![
            host_list(t, "Record only", "Every host", &settings.only, CaptureField::Only),
            host_list(t, "Never record", "None", &settings.never, CaptureField::Never),
            host_list(t, "Decrypt HTTPS for", "None", &settings.decrypt, CaptureField::Decrypt),
            text("Separate hosts with commas; *.example.com covers every subdomain. A program must trust the certificate from Settings > Security before its HTTPS can be decrypted.")
                .size(TEXT_CAPTION)
                .line_height(line(LINE_SM))
                .color(t.text_muted),
        ]
        .spacing(SPACE_MD),
    )
    .padding([SPACE_MD, SPACE_LG])
    .width(Length::Fill)
    .into()
}

fn host_list<'a>(
    t: &'static Tokens,
    label: &'static str,
    placeholder: &'static str,
    value: &'a str,
    list: CaptureField,
) -> Element<'a, Message> {
    row![
        text(label)
            .size(TEXT_SM)
            .color(t.text_muted)
            .width(LABEL_WIDTH),
        text_input(placeholder, value)
            .on_input(move |text| Message::Capture(CaptureMsg::FieldEdited(list, text)))
            .size(TEXT_SM)
            .padding([SPACE_XS, SPACE_MD])
            .width(FIELD_WIDTH)
            .style(move |_: &iced::Theme, s| field::field(t, s)),
    ]
    .align_y(Alignment::Center)
    .into()
}
