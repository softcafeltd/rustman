use iced::widget::{Space, column, pick_list, row, text, text_input};
use iced::{Alignment, Element, Length};

use crate::app::AppState;
use crate::domain::model::{AuthField, AuthKind, AuthSettings};
use crate::domain::oauth2::{OAuth2Field, OAuth2Grant};
use crate::message::{AuthDialogMsg, Message, SidebarMsg};
use crate::state::sidebar::AuthTarget;
use crate::state::tabs::TokenFetch;
use crate::ui::components::Surface;
use crate::ui::components::button::{Size, Variant, button_on};
use crate::ui::components::field;
use crate::ui::styles;
use crate::ui::theme::{CONTROL_XL, LINE_MD, SPACE_LG, SPACE_MD, TEXT_MD, TEXT_SM, Tokens, line};

use super::{Dialog, WIDE, cancel, confirm, paragraph, title};

const LABEL_WIDTH: f32 = 112.0;
const PICKER_WIDTH: f32 = 220.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Choice {
    id: &'static str,
    label: &'static str,
}

impl std::fmt::Display for Choice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label)
    }
}

const FOLDER_TYPES: &[Choice] = &[
    Choice {
        id: "inherit",
        label: "Inherit from parent",
    },
    Choice {
        id: "none",
        label: "No Auth",
    },
    Choice {
        id: "bearer",
        label: "Bearer Token",
    },
    Choice {
        id: "basic",
        label: "Basic Auth",
    },
    Choice {
        id: "apikey",
        label: "API Key",
    },
    Choice {
        id: "jwt-user",
        label: "JWT (HS256)",
    },
    Choice {
        id: "oauth2",
        label: "OAuth 2.0",
    },
    Choice {
        id: "digest",
        label: "Digest Auth",
    },
    Choice {
        id: "aws-sigv4",
        label: "AWS Signature",
    },
];

const KEY_LOCATIONS: &[Choice] = &[
    Choice {
        id: "header",
        label: "Header",
    },
    Choice {
        id: "query",
        label: "Query Params",
    },
];

const GRANTS: &[Choice] = &[
    Choice {
        id: "manual",
        label: "Access token",
    },
    Choice {
        id: "client_credentials",
        label: "Client credentials",
    },
    Choice {
        id: "password",
        label: "Password credentials",
    },
];

fn send(msg: AuthDialogMsg) -> Message {
    Message::Sidebar(SidebarMsg::AuthDialog(msg))
}

fn picked(list: &'static [Choice], id: &str) -> Option<Choice> {
    list.iter().copied().find(|c| c.id == id)
}

fn kind_id(kind: AuthKind) -> &'static str {
    crate::domain::request::AuthType::from(kind).as_str()
}

fn label_cell<'a>(t: &'a Tokens, label: &'static str) -> Element<'a, Message> {
    text(label)
        .size(TEXT_SM)
        .color(t.on_raised.text_muted)
        .width(LABEL_WIDTH)
        .into()
}

fn input_row<'a>(
    t: &'a Tokens,
    label: &'static str,
    placeholder: &'static str,
    value: &'a str,
    field_id: AuthField,
) -> Element<'a, Message> {
    row![
        label_cell(t, label),
        text_input(placeholder, value)
            .on_input(move |text| send(AuthDialogMsg::Edited(field_id, text)))
            .size(TEXT_MD)
            .line_height(line(LINE_MD))
            .padding([(CONTROL_XL - LINE_MD) / 2.0, SPACE_LG])
            .width(Length::Fill)
            .style(move |_, s| field::field_on(t, s, Surface::Raised)),
    ]
    .spacing(SPACE_MD)
    .align_y(Alignment::Center)
    .into()
}

fn picker_row<'a>(
    t: &'a Tokens,
    label: &'static str,
    list: &'static [Choice],
    selected: &str,
    on_pick: impl Fn(&'static str) -> Message + 'a,
) -> Element<'a, Message> {
    row![
        label_cell(t, label),
        pick_list(list, picked(list, selected), move |c: Choice| on_pick(c.id))
            .text_size(TEXT_SM)
            .padding([5, 10])
            .style(styles::pick_list)
            .width(PICKER_WIDTH),
    ]
    .spacing(SPACE_MD)
    .align_y(Alignment::Center)
    .into()
}

fn oauth2_rows<'a>(
    t: &'a Tokens,
    auth: &'a AuthSettings,
    fetch: &'a TokenFetch,
) -> Vec<Element<'a, Message>> {
    let oauth2 = &auth.oauth2;
    let field = |label, placeholder, value, f| {
        input_row(t, label, placeholder, value, AuthField::OAuth2(f))
    };
    let mut rows = vec![picker_row(
        t,
        "Grant",
        GRANTS,
        oauth2.grant.as_str(),
        |id| send(AuthDialogMsg::GrantChanged(id.to_owned())),
    )];
    if oauth2.grant != OAuth2Grant::Manual {
        rows.push(field(
            "Token URL",
            "Where the access token is requested",
            &oauth2.token_url,
            OAuth2Field::TokenUrl,
        ));
        rows.push(field(
            "Client ID",
            "Client ID",
            &oauth2.client_id,
            OAuth2Field::ClientId,
        ));
        rows.push(field(
            "Client secret",
            "Client secret",
            &oauth2.client_secret,
            OAuth2Field::ClientSecret,
        ));
        rows.push(field(
            "Scope",
            "Space-separated scopes",
            &oauth2.scope,
            OAuth2Field::Scope,
        ));
    }
    if oauth2.grant == OAuth2Grant::Password {
        rows.push(field(
            "Username",
            "Username",
            &oauth2.username,
            OAuth2Field::Username,
        ));
        rows.push(field(
            "Password",
            "Password",
            &oauth2.password,
            OAuth2Field::Password,
        ));
    }
    rows.push(field(
        "Access token",
        "Paste a token or get one below",
        &oauth2.access_token,
        OAuth2Field::AccessToken,
    ));
    rows.push(field(
        "Header prefix",
        "Bearer",
        &oauth2.header_prefix,
        OAuth2Field::HeaderPrefix,
    ));
    if oauth2.grant != OAuth2Grant::Manual {
        let fetching = *fetch == TokenFetch::Fetching;
        let get = button_on(
            t,
            Surface::Raised,
            if fetching {
                "Getting token…"
            } else {
                "Get token"
            },
            Variant::Secondary,
            Size::Large,
        )
        .on_press_maybe((!fetching).then(|| send(AuthDialogMsg::FetchToken)));
        let status: Element<'a, Message> = match fetch {
            TokenFetch::Idle | TokenFetch::Fetching => Space::new().into(),
            TokenFetch::Done => text("Token received. Save to keep it.")
                .size(TEXT_SM)
                .color(t.on_raised.text_muted)
                .into(),
            TokenFetch::Failed(error) => text(error.as_str())
                .size(TEXT_SM)
                .color(t.on_raised.status.error)
                .into(),
        };
        rows.push(
            row![Space::new().width(LABEL_WIDTH), get, status]
                .spacing(SPACE_MD)
                .align_y(Alignment::Center)
                .into(),
        );
    }
    rows
}

fn fields<'a>(
    t: &'a Tokens,
    auth: &'a AuthSettings,
    fetch: &'a TokenFetch,
) -> Vec<Element<'a, Message>> {
    match auth.active {
        AuthKind::Bearer => vec![input_row(
            t,
            "Token",
            "Paste a token",
            &auth.bearer.token,
            AuthField::BearerToken,
        )],
        AuthKind::Basic => vec![
            input_row(
                t,
                "Username",
                "Username",
                &auth.basic.user,
                AuthField::BasicUser,
            ),
            input_row(
                t,
                "Password",
                "Password",
                &auth.basic.pass,
                AuthField::BasicPass,
            ),
        ],
        AuthKind::ApiKey => vec![
            input_row(
                t,
                "Key",
                "e.g. X-API-Key",
                &auth.api_key.name,
                AuthField::ApiKeyName,
            ),
            input_row(
                t,
                "Value",
                "Paste the key",
                &auth.api_key.value,
                AuthField::ApiKeyValue,
            ),
            picker_row(
                t,
                "Add to",
                KEY_LOCATIONS,
                auth.api_key.location.as_str(),
                |id| send(AuthDialogMsg::ApiKeyLocationChanged(id.to_owned())),
            ),
        ],
        AuthKind::Jwt => vec![
            input_row(
                t,
                "Subject",
                "sub claim, e.g. user-42",
                &auth.jwt.subject,
                AuthField::JwtSubject,
            ),
            input_row(
                t,
                "Secret",
                "HMAC signing secret",
                &auth.jwt.secret,
                AuthField::JwtSecret,
            ),
        ],
        AuthKind::OAuth2 => oauth2_rows(t, auth, fetch),
        AuthKind::Digest => vec![
            input_row(
                t,
                "Username",
                "Username",
                &auth.digest.user,
                AuthField::DigestUser,
            ),
            input_row(
                t,
                "Password",
                "Password",
                &auth.digest.pass,
                AuthField::DigestPass,
            ),
        ],
        AuthKind::AwsSigV4 => vec![
            input_row(
                t,
                "Access key",
                "AKIA…",
                &auth.aws_sigv4.access_key,
                AuthField::AwsAccessKey,
            ),
            input_row(
                t,
                "Secret key",
                "Secret access key",
                &auth.aws_sigv4.secret_key,
                AuthField::AwsSecretKey,
            ),
            input_row(
                t,
                "Session token",
                "Only for temporary credentials",
                &auth.aws_sigv4.session_token,
                AuthField::AwsSessionToken,
            ),
            input_row(
                t,
                "Region",
                "e.g. us-east-1",
                &auth.aws_sigv4.region,
                AuthField::AwsRegion,
            ),
            input_row(
                t,
                "Service",
                "e.g. execute-api, s3",
                &auth.aws_sigv4.service,
                AuthField::AwsService,
            ),
        ],
        AuthKind::None | AuthKind::Cookie | AuthKind::Inherit => Vec::new(),
    }
}

fn summary(target: &AuthTarget, kind: AuthKind) -> &'static str {
    match (target, kind) {
        (_, AuthKind::Inherit) => "This folder sends what the folder or collection above it sends.",
        (AuthTarget::Collection(_), AuthKind::None) => {
            "Requests and folders that inherit send no authorization."
        }
        (AuthTarget::Group(_), AuthKind::None) => {
            "Requests in this folder that inherit send no authorization."
        }
        (AuthTarget::Collection(_), _) => "Requests and folders that inherit send this.",
        (AuthTarget::Group(_), _) => "Requests and folders inside that inherit send this.",
    }
}

pub(in crate::ui::layout) fn auth_dialog(state: &AppState) -> Element<'_, Message> {
    let t = state.tokens();
    let Some(dialog) = &state.sidebar.auth_dialog else {
        return Space::new().into();
    };
    let (name, types): (&str, &'static [Choice]) = match &dialog.target {
        AuthTarget::Collection(id) => (
            state
                .collections
                .iter()
                .find(|c| &c.id == id)
                .map_or("", |c| c.name.as_str()),
            &FOLDER_TYPES[1..],
        ),
        AuthTarget::Group(id) => (
            state
                .groups
                .iter()
                .find(|g| &g.id == id)
                .map_or("", |g| g.name.as_str()),
            FOLDER_TYPES,
        ),
    };
    let mut body = column![
        paragraph(t, summary(&dialog.target, dialog.draft.active)),
        Space::new().height(SPACE_LG),
        picker_row(t, "Type", types, kind_id(dialog.draft.active), |id| {
            send(AuthDialogMsg::TypeChanged(id.to_owned()))
        }),
    ]
    .spacing(SPACE_MD)
    .width(Length::Fill);
    for element in fields(t, &dialog.draft, &dialog.token_fetch) {
        body = body.push(element);
    }
    Dialog {
        width: WIDE,
        title: title(t, "Auth"),
        subtitle: Some(paragraph(t, name)),
        body: body.into(),
        footer: vec![
            cancel(t, "Cancel", send(AuthDialogMsg::Closed)),
            confirm(t, "Save", send(AuthDialogMsg::Saved)),
        ],
        dismiss: send(AuthDialogMsg::Closed),
    }
    .view(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::request::ApiKeyLocation;

    #[test]
    fn every_choice_id_round_trips_through_the_parsers() {
        for c in FOLDER_TYPES {
            let parsed: crate::domain::request::AuthType = c.id.parse().unwrap();
            assert_eq!(parsed.as_str(), c.id, "{}", c.label);
        }
        for c in KEY_LOCATIONS {
            let parsed: ApiKeyLocation = c.id.parse().unwrap();
            assert_eq!(parsed.as_str(), c.id, "{}", c.label);
        }
        for c in GRANTS {
            assert_eq!(OAuth2Grant::from_id(c.id).as_str(), c.id, "{}", c.label);
        }
    }
}
