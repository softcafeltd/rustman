use iced::widget::{Space, button, column, container, row, text, text_input};
use iced::{Alignment, Background, Border, Element, Length, Padding};

use crate::app::AppState;
use crate::message::{Message, SettingsMsg, TlsOption};
use crate::services::http::TlsPin;
use crate::state::network::NetworkField;
use crate::ui::components::button::{Size, Variant, button_on};
use crate::ui::components::tooltip::tooltip;
use crate::ui::components::{Surface, field};
use crate::ui::icons;
use crate::ui::theme::{
    CONTROL_SM, MONO, RADIUS_XS, SPACE_LG, SPACE_MD, SPACE_XL, SPACE_XS, TEXT_CAPTION, TEXT_SM,
    Tokens,
};

use super::{Page, rows, section, setting_row, switch};

const PATH_FIELD_WIDTH: f32 = 340.0;

pub fn view<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    let tls = state.tls_options;
    let toggle = |label, hint, on, option| {
        setting_row(
            t,
            label,
            hint,
            switch(
                t,
                on,
                Message::Settings(SettingsMsg::TlsOptionToggled(option)),
            ),
        )
    };
    column![
        rows(
            t,
            vec![
                toggle(
                    "Send HTTP/1.1 only",
                    "Try this first. Some servers close the connection when offered HTTP/2 instead of declining it.",
                    tls.http1_only,
                    TlsOption::Http1Only,
                ),
                toggle(
                    "Ignore certificate errors",
                    "Accept self-signed, internal-CA and mismatched certificates on every request, like curl -k, until you turn this off. The status bar warns while it's on.",
                    tls.accept_invalid_certs,
                    TlsOption::AcceptInvalidCerts,
                ),
                toggle("Force TLS 1.2", "Pin the handshake to TLS 1.2, for servers that fail on 1.3.", tls.pin == TlsPin::Tls12, TlsOption::ForceTls12),
                toggle("Force TLS 1.3", "Pin the handshake to TLS 1.3.", tls.pin == TlsPin::Tls13, TlsOption::ForceTls13),
            ],
        ),
        text("Changes apply to the next request; open connections are dropped.").size(TEXT_SM).color(t.on_raised.text_muted),
        section(
            t,
            "Certificates",
            "PEM files. A certificate authority is trusted on top of the system's; a client certificate is sent to servers that ask for one.",
            rows(
                t,
                vec![
                    network_row(state, t, "Certificate authority", "For servers signed by a private or company CA.", NetworkField::CaPem, "C:\\certs\\company-ca.pem"),
                    network_row(state, t, "Client certificate", "For servers that require mutual TLS.", NetworkField::ClientCertPem, "client.pem"),
                    network_row(state, t, "Client private key", "Unencrypted PEM key that belongs to the client certificate.", NetworkField::ClientKeyPem, "client.key"),
                ],
            ),
        ),
        section(
            t,
            "Proxy",
            "Sends every request through this proxy instead of the ones HTTP_PROXY and HTTPS_PROXY name. Localhost always goes direct.",
            rows(
                t,
                vec![
                    network_row(state, t, "Proxy URL", "Include user:password@ when the proxy needs a login.", NetworkField::ProxyUrl, "http://127.0.0.1:3128"),
                    network_row(state, t, "Skip the proxy for", "Comma-separated hosts, domains or IP ranges.", NetworkField::ProxyBypass, "internal.corp, 10.0.0.0/8"),
                ],
            ),
        ),
        apply_bar(state, t),
        setting_row(
            t,
            "Cookies",
            "Cookies set by responses are kept until the app closes and sent back to the same site. View, edit or delete them here.",
            button_on(t, Surface::Raised, "Manage cookies…", Variant::Secondary, Size::Regular)
                .on_press(Message::Cookies(crate::message::CookiesMsg::Opened)),
        ),
    ]
    .spacing(SPACE_XL)
    .into()
}

fn network_row<'a>(
    state: &'a AppState,
    t: &'static Tokens,
    label: &'static str,
    description: &'static str,
    which: NetworkField,
    placeholder: &'static str,
) -> Element<'a, Message> {
    let input = text_input(placeholder, state.network_draft.field(which))
        .on_input(move |text| Message::Settings(SettingsMsg::NetworkEdited(which, text)))
        .font(MONO)
        .size(TEXT_SM)
        .padding([SPACE_XS + 1.0, SPACE_MD])
        .width(PATH_FIELD_WIDTH)
        .style(move |_, s| field::field_on(t, s, Surface::Raised));
    let mut control = row![input].spacing(SPACE_XS).align_y(Alignment::Center);
    if which.is_file() {
        control = control.push(
            button_on(
                t,
                Surface::Raised,
                "Browse…",
                Variant::Secondary,
                Size::Regular,
            )
            .on_press(Message::Settings(SettingsMsg::NetworkBrowse(which))),
        );
    }
    setting_row(t, label, description, control)
}

/// Apply and Revert while the edited settings differ from the ones in use,
/// and why the last Apply was refused.
fn apply_bar<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    let edited = state.network_draft != state.network;
    let status: Element<'a, Message> = match (&state.network_error, edited) {
        (Some(error), _) => text(error.as_str())
            .size(TEXT_SM)
            .color(t.status.error)
            .into(),
        (None, true) => text("Not in use until you apply them.")
            .size(TEXT_SM)
            .color(t.on_raised.text_muted)
            .into(),
        (None, false) => Space::new().into(),
    };
    row![
        container(status).width(Length::Fill),
        button_on(
            t,
            Surface::Raised,
            "Revert",
            Variant::Secondary,
            Size::Regular
        )
        .on_press_maybe(edited.then_some(Message::Settings(SettingsMsg::NetworkReverted))),
        button_on(t, Surface::Raised, "Apply", Variant::Primary, Size::Regular)
            .on_press_maybe(edited.then_some(Message::Settings(SettingsMsg::NetworkApplied))),
    ]
    .spacing(SPACE_MD)
    .padding(Padding {
        top: SPACE_LG,
        ..Padding::ZERO
    })
    .align_y(Alignment::Center)
    .into()
}

/// The status-bar note while a proxy or a private certificate authority is
/// in use, so a request that behaves oddly has an obvious suspect.
pub fn network_chip<'a>(state: &AppState, t: &'a Tokens) -> Option<Element<'a, Message>> {
    let label = match (
        state.network.uses_proxy(),
        !state.network.ca_pem.trim().is_empty(),
    ) {
        (true, true) => "Proxy and private CA",
        (true, false) => "Proxy on",
        (false, true) => "Private CA",
        (false, false) => return None,
    };
    let pill = button(text(label).size(TEXT_CAPTION).color(t.text))
        .height(CONTROL_SM - SPACE_XS)
        .padding(Padding::from([0.0, SPACE_MD]))
        .on_press(Message::Settings(SettingsMsg::PageSelected(Page::Network)))
        .style(move |_, _| button::Style {
            background: Some(Background::Color(t.surface)),
            text_color: t.text,
            border: Border {
                radius: RADIUS_XS.into(),
                color: t.border,
                width: 1.0,
            },
            ..Default::default()
        });
    let tip = "Requests use the network settings from Network & TLS. Click to change them.";
    Some(
        container(tooltip(t, pill, tip, None))
            .padding(Padding {
                left: SPACE_XS,
                ..Padding::ZERO
            })
            .into(),
    )
}

/// The status-bar warning while certificate checks are off. It holds for
/// every request and survives restarts, so it stays in sight until turned
/// off; a click opens this page.
pub fn tls_chip<'a>(state: &AppState, t: &'a Tokens) -> Option<Element<'a, Message>> {
    if !state.tls_options.accept_invalid_certs {
        return None;
    }
    let content = row![
        icons::shield_alert().size(TEXT_SM).color(t.status.error),
        text("TLS checks off").size(TEXT_CAPTION).color(t.text),
    ]
    .spacing(SPACE_XS + 2.0)
    .align_y(Alignment::Center);
    let pill = button(content)
        .height(CONTROL_SM - SPACE_XS)
        .padding(Padding::from([0.0, SPACE_MD]))
        .on_press(Message::Settings(SettingsMsg::PageSelected(Page::Network)))
        .style(move |_, _| button::Style {
            background: Some(Background::Color(t.error_soft)),
            text_color: t.text,
            border: Border {
                radius: RADIUS_XS.into(),
                ..Border::default()
            },
            ..Default::default()
        });
    let tip = "Certificates aren't checked on any request. Click to change it in Network & TLS.";
    Some(
        container(tooltip(t, pill, tip, None))
            .padding(Padding {
                left: SPACE_XS,
                ..Padding::ZERO
            })
            .into(),
    )
}

#[cfg(test)]
mod tests {
    use crate::message::{Message, SettingsMsg};
    use crate::state::network::NetworkField;

    fn send(state: &mut crate::app::AppState, msg: SettingsMsg) {
        let _ = crate::app::update::update(state, Message::Settings(msg));
    }

    fn fixture(name: &str) -> String {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("crates/rustman-http/tests/fixtures/tls")
            .join(name)
            .display()
            .to_string()
    }

    #[test]
    fn a_refused_apply_keeps_the_settings_in_use_and_says_why() {
        let dir = crate::test_support::TempDir::new("network-apply");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        send(
            &mut state,
            SettingsMsg::NetworkEdited(NetworkField::CaPem, fixture("missing.pem")),
        );
        send(&mut state, SettingsMsg::NetworkApplied);
        assert!(state.network.is_empty(), "nothing broken is put in use");
        let error = state.network_error.clone().unwrap();
        assert!(error.contains("missing.pem"), "{error}");
        state.settings_page = Some(super::Page::Network);
        std::hint::black_box(crate::ui::layout::view(&state));

        send(
            &mut state,
            SettingsMsg::NetworkEdited(NetworkField::CaPem, fixture("ca.pem")),
        );
        assert!(state.network_error.is_none(), "editing clears the refusal");
        send(
            &mut state,
            SettingsMsg::NetworkEdited(NetworkField::ProxyUrl, "http://127.0.0.1:3128".into()),
        );
        send(&mut state, SettingsMsg::NetworkApplied);
        assert_eq!(state.network_error, None);
        assert_eq!(state.network.ca_pem, fixture("ca.pem"));
        assert!(state.http().is_ok());
        assert!(super::network_chip(&state, state.tokens()).is_some());

        send(
            &mut state,
            SettingsMsg::NetworkEdited(NetworkField::ProxyUrl, String::new()),
        );
        send(&mut state, SettingsMsg::NetworkReverted);
        assert_eq!(state.network_draft, state.network);
    }

    #[test]
    fn the_tls_chip_shows_only_while_certificate_checks_are_off() {
        let dir = crate::test_support::TempDir::new("tls-chip");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        let t = state.tokens();
        assert!(super::tls_chip(&state, t).is_none());
        state.tls_options.accept_invalid_certs = true;
        assert!(super::tls_chip(&state, t).is_some());
    }
}
