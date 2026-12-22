use iced::widget::{Space, column, row, text, text_input};
use iced::{Alignment, Element, Length};
use rustman_store::vault::VaultStatus;

use crate::app::AppState;
use crate::message::{Message, SettingsMsg};
use crate::ui::components::button::{Size, Variant, button_on};
use crate::ui::components::{Surface, field};
use crate::ui::icons;
use crate::ui::theme::{
    ICON_MD, LINE_SM, SPACE_MD, SPACE_XS, TEXT_MD, TEXT_SM, Tokens, UI_FONT_MEDIUM, line,
};

use super::{hint, rows, setting_row, switch};

const KEY_FIELD_WIDTH: f32 = 380.0;

pub fn view<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    let vault = &state.vault;
    let mut items = vec![status(state, t)];
    if matches!(vault.status, Some(VaultStatus::Sealed { .. })) {
        items.push(recovery_export(state, t));
    }
    items.push(recovery_import(state, t));
    items.push(setting_row(
        t,
        "Require encryption",
        "Save nothing when secrets can't be encrypted, instead of saving them unencrypted. Takes effect at the next start.",
        switch(
            t,
            vault.require,
            Message::Settings(SettingsMsg::VaultRequireToggled),
        ),
    ));
    items.push(setting_row(
        t,
        "Mask secrets in history",
        "Keep passwords, tokens and cookies out of history. Opening an entry takes them from the saved request it was sent from.",
        switch(
            t,
            !state.history_keeps_secrets,
            Message::Settings(SettingsMsg::HistoryMaskToggled),
        ),
    ));
    items.push(capture_certificate(state, t));
    let mut page = column![rows(t, items)].spacing(SPACE_MD);
    for outcome in [&vault.outcome, &state.capture.ca_outcome]
        .into_iter()
        .flatten()
    {
        let (message, color) = match outcome {
            Ok(message) => (message.as_str(), t.status.success),
            Err(message) => (message.as_str(), t.status.error),
        };
        page = page.push(text(message).size(TEXT_SM).color(color));
    }
    page.into()
}

fn status<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    let vault = &state.vault;
    let (glyph, color, headline, detail) = match &vault.status {
        Some(VaultStatus::Sealed { keyring, .. }) => (
            icons::lock(),
            t.status.success,
            "Secrets are encrypted on this computer",
            format!(
                "The key is kept in {keyring}. {} stored {} encrypted.",
                vault.sealed.unwrap_or(0),
                if vault.sealed == Some(1) {
                    "value is"
                } else {
                    "values are"
                }
            ),
        ),
        Some(VaultStatus::Plaintext { reason }) => (
            icons::shield_alert(),
            t.status.warning,
            "Secrets are stored unencrypted",
            format!("Rustman stores them as they are because {reason}"),
        ),
        Some(VaultStatus::Locked(locked)) => (
            icons::shield_alert(),
            t.status.error,
            "Encrypted data can't be opened",
            format!("{locked} Until then nothing is saved."),
        ),
        None => (
            icons::shield_alert(),
            t.status.warning,
            "No data is open",
            "Rustman couldn't open its database, so there is nothing to encrypt.".to_owned(),
        ),
    };
    row![
        glyph.size(ICON_MD).color(color),
        column![
            text(headline)
                .size(TEXT_MD)
                .font(UI_FONT_MEDIUM)
                .color(t.text),
            text(detail)
                .size(TEXT_SM)
                .line_height(line(LINE_SM))
                .color(t.on_raised.text_muted),
        ]
        .spacing(SPACE_XS)
        .width(Length::Fill),
    ]
    .spacing(SPACE_MD)
    .align_y(Alignment::Start)
    .into()
}

fn recovery_export<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    let Some(shown) = &state.vault.recovery_shown else {
        return setting_row(
            t,
            "Recovery key",
            "Keep a copy somewhere safe. It opens this data on another computer or after the keyring is cleared.",
            button_on(
                t,
                Surface::Raised,
                "Show recovery key",
                Variant::Secondary,
                Size::Regular,
            )
            .on_press(Message::Settings(SettingsMsg::VaultRecoveryShown)),
        );
    };
    column![
        setting_row(
            t,
            "Recovery key",
            "Anyone with this key and your data file can read your secrets.",
            Space::new(),
        ),
        row![
            text_input("", shown.0.as_str())
                .size(TEXT_SM)
                .padding([SPACE_XS + 1.0, SPACE_MD])
                .width(KEY_FIELD_WIDTH)
                .style(move |_, s| field::field_on(t, s, Surface::Raised)),
            Space::new().width(Length::Fill),
            button_on(
                t,
                Surface::Raised,
                "Copy",
                Variant::Secondary,
                Size::Regular
            )
            .on_press(Message::Settings(SettingsMsg::VaultRecoveryCopied)),
            button_on(
                t,
                Surface::Raised,
                "Hide",
                Variant::Secondary,
                Size::Regular
            )
            .on_press(Message::Settings(SettingsMsg::VaultRecoveryHidden)),
        ]
        .spacing(SPACE_MD)
        .align_y(Alignment::Center),
    ]
    .spacing(SPACE_MD)
    .into()
}

fn recovery_import<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    let vault = &state.vault;
    let ready = !vault.importing && !vault.import_text.trim().is_empty();
    column![
        column![
            super::body_text(t, "Import recovery key"),
            hint(
                t,
                "Paste the key saved from this data to unlock it on this computer.",
            ),
        ],
        row![
            text_input("Recovery key", vault.import_text.as_str())
                .on_input(|v| Message::Settings(SettingsMsg::VaultImportEdited(v)))
                .on_submit_maybe(ready.then_some(Message::Settings(SettingsMsg::VaultImported)))
                .secure(true)
                .size(TEXT_SM)
                .padding([SPACE_XS + 1.0, SPACE_MD])
                .width(KEY_FIELD_WIDTH)
                .style(move |_, s| field::field_on(t, s, Surface::Raised)),
            Space::new().width(Length::Fill),
            button_on(
                t,
                Surface::Raised,
                if vault.importing {
                    "Importing…"
                } else {
                    "Import"
                },
                Variant::Secondary,
                Size::Regular,
            )
            .on_press_maybe(ready.then_some(Message::Settings(SettingsMsg::VaultImported))),
        ]
        .spacing(SPACE_MD)
        .align_y(Alignment::Center),
    ]
    .spacing(SPACE_MD)
    .into()
}

fn capture_certificate<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    let is_encrypted = matches!(state.vault.status, Some(VaultStatus::Sealed { .. }));
    let ca = state.capture.ca.as_ref();
    let detail = match ca {
        _ if !is_encrypted => {
            "Needs encrypted storage: the certificate's private key is never stored as it is."
        }
        None => {
            "Lets the capture proxy read HTTPS to hosts you choose. Export it and add it yourself to the program you want to look into; Rustman never installs it."
        }
        Some(_) => {
            "Anything that trusts this certificate accepts whatever Rustman's key signs. Trust it only in the program you want to look into, and remove it afterwards."
        }
    };
    let export = button_on(
        t,
        Surface::Raised,
        "Export certificate…",
        Variant::Secondary,
        Size::Regular,
    )
    .on_press_maybe(is_encrypted.then_some(Message::Settings(SettingsMsg::ProxyCaExportAsked)));
    let mut content =
        column![setting_row(t, "HTTPS capture certificate", detail, export)].spacing(SPACE_MD);
    if let Some(ca) = ca {
        let created = rustman_core::time::iso_timestamp(ca.created_at);
        content = content.push(
            row![
                column![
                    text(format!(
                        "{}, created {}",
                        ca.name,
                        created.get(..10).unwrap_or(&created)
                    ))
                    .size(TEXT_MD)
                    .color(t.text),
                    text(format!("SHA-256 {}", ca.fingerprint))
                        .size(TEXT_SM)
                        .line_height(line(LINE_SM))
                        .color(t.on_raised.text_muted),
                ]
                .width(Length::Fill),
                button_on(
                    t,
                    Surface::Raised,
                    "Replace certificate",
                    Variant::Secondary,
                    Size::Regular,
                )
                .on_press_maybe(
                    is_encrypted.then_some(Message::Settings(SettingsMsg::ProxyCaReplaceAsked)),
                ),
            ]
            .spacing(SPACE_MD)
            .align_y(Alignment::Center),
        );
    }
    content.into()
}
