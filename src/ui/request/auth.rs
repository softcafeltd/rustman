use iced::{
    Alignment, Element, Length,
    widget::{Space, button, column, container, pick_list, row, text, text_input},
};

use crate::{
    domain::model::AuthField,
    domain::oauth2::{OAuth2Auth, OAuth2Field, OAuth2Grant},
    domain::request::AuthType,
    message::{Message, RequestMsg},
    state::tabs::{RequestTabState, TokenFetch},
    state::var_card::auth_field,
    ui::{
        icons::{self, eye, eye_closed},
        request::var_card::Vars,
        styles::{self, tip},
        theme::{ICON_SM, Palette, TEXT_CAPTION, TEXT_MD, TEXT_SM},
        widgets::var_hover::{FieldText, Overdraw},
    },
};

/// Width of the label column, so every field lines up.
const LABEL_WIDTH: f32 = 96.0;

/// A pick-list entry: the stored id (`AuthType::as_str`, what
/// `AuthTypeChanged` parses) plus the label people read. The list used to
/// show the raw ids — "apikey", "jwt-user" — straight from the enum.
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

const AUTH_TYPES: &[Choice] = &[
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
    Choice {
        id: "cookie",
        label: "Cookie",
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

fn choice(list: &'static [Choice], id: &str) -> Option<Choice> {
    list.iter().copied().find(|c| c.id == id)
}

pub fn view<'a>(tab: &'a RequestTabState, vars: Vars<'a>) -> Element<'a, Message> {
    let type_picker = row![
        field_label("Type"),
        pick_list(
            AUTH_TYPES,
            choice(AUTH_TYPES, tab.auth_type.as_str()),
            |c: Choice| Message::Request(RequestMsg::AuthTypeChanged(c.id.to_owned()))
        )
        .text_size(TEXT_SM)
        .padding([5, 10])
        .style(styles::pick_list)
        .width(180),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let fields: Element<Message> = match &tab.auth_type {
        AuthType::Bearer => column![
            labeled_input(&vars, "Token", "Paste a token", &tab.bearer_token, |s| {
                Message::Request(RequestMsg::BearerTokenChanged(s))
            }),
            hint("Sent as  Authorization: Bearer <token>"),
        ]
        .spacing(6)
        .into(),

        AuthType::Basic => {
            let (eye_icon, eye_tip) = if tab.show_basic_pass {
                (eye_closed(), "Hide password")
            } else {
                (eye(), "Show password")
            };

            column![
                labeled_input(&vars, "Username", "Username", &tab.basic_user, |s| {
                    Message::Request(RequestMsg::BasicUserChanged(s))
                }),
                row![
                    labeled_input_secure(
                        &vars,
                        "Password",
                        "Password",
                        &tab.basic_pass,
                        !tab.show_basic_pass,
                        |s| { Message::Request(RequestMsg::BasicPassChanged(s)) }
                    ),
                    tip(
                        button(eye_icon.size(ICON_SM).color(Palette::text_muted()))
                            .on_press_maybe(
                                (!tab.basic_pass.is_empty()).then_some(Message::Request(
                                    RequestMsg::ToggleBasicPassVisibility
                                ))
                            )
                            .style(styles::ghost_button)
                            .padding(6),
                        eye_tip,
                    ),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                hint("Sent as  Authorization: Basic base64(username:password)"),
            ]
            .spacing(6)
            .into()
        }

        AuthType::ApiKey => column![
            labeled_input(&vars, "Key", "e.g. X-API-Key", &tab.api_key_name, |s| {
                Message::Request(RequestMsg::ApiKeyNameChanged(s))
            }),
            labeled_input(&vars, "Value", "Paste the key", &tab.api_key_value, |s| {
                Message::Request(RequestMsg::ApiKeyValueChanged(s))
            }),
            row![
                field_label("Add to"),
                pick_list(
                    KEY_LOCATIONS,
                    choice(KEY_LOCATIONS, tab.api_key_location.as_str()),
                    |c: Choice| Message::Request(RequestMsg::ApiKeyLocationChanged(
                        c.id.to_owned()
                    ))
                )
                .text_size(TEXT_SM)
                .padding([5, 10])
                .style(styles::pick_list)
                .width(180),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(6)
        .into(),

        AuthType::Cookie => column![
            labeled_input(
                &vars,
                "Cookie",
                "name=value; other=value",
                &tab.cookie_string,
                |s| { Message::Request(RequestMsg::CookieStringChanged(s)) }
            ),
            hint("Sent as the Cookie header on every request from this tab"),
        ]
        .spacing(6)
        .into(),

        AuthType::JwtUser => column![
            labeled_input(
                &vars,
                "Subject",
                "sub claim, e.g. user-42",
                &tab.jwt_subject,
                |s| { Message::Request(RequestMsg::JwtSubjectChanged(s)) }
            ),
            labeled_input(
                &vars,
                "Secret",
                "HMAC signing secret",
                &tab.jwt_secret,
                |s| { Message::Request(RequestMsg::JwtSecretChanged(s)) }
            ),
            row![
                field_label("Algorithm"),
                pick_list(&["HS256"][..], Some(tab.jwt_algo.as_str()), |s| {
                    Message::Request(RequestMsg::JwtAlgoChanged(s.to_owned()))
                })
                .text_size(TEXT_SM)
                .padding([5, 10])
                .style(styles::pick_list)
                .width(120),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            hint("A fresh token is signed for every request (exp = now + 1h)"),
        ]
        .spacing(6)
        .into(),

        AuthType::OAuth2 => oauth2_fields(tab, &vars),

        AuthType::Digest => {
            let input = |label, placeholder, field, value| {
                labeled_input(&vars, label, placeholder, value, move |s| {
                    Message::Request(RequestMsg::AuthEdited(field, s))
                })
            };
            column![
                input("Username", "Username", AuthField::DigestUser, &tab.digest.user),
                input("Password", "Password", AuthField::DigestPass, &tab.digest.pass),
                hint("The request is sent once, and again with a Digest header when the server answers 401 with a Digest challenge"),
            ]
            .spacing(6)
            .into()
        }

        AuthType::AwsSigV4 => {
            let aws = &tab.aws_sigv4;
            let input = |label, placeholder, field, value| {
                labeled_input(&vars, label, placeholder, value, move |s| {
                    Message::Request(RequestMsg::AuthEdited(field, s))
                })
            };
            column![
                input("Access key", "AKIA…", AuthField::AwsAccessKey, &aws.access_key),
                input("Secret key", "Secret access key", AuthField::AwsSecretKey, &aws.secret_key),
                input("Session token", "Only for temporary credentials", AuthField::AwsSessionToken, &aws.session_token),
                input("Region", "e.g. us-east-1", AuthField::AwsRegion, &aws.region),
                input("Service", "e.g. execute-api, s3", AuthField::AwsService, &aws.service),
                hint("Signed when sent, with the time of sending. A file upload is signed only for s3 (UNSIGNED-PAYLOAD)"),
            ]
            .spacing(6)
            .into()
        }

        AuthType::Inherit => inherit_notice(),

        AuthType::None => no_auth(),
    };

    let col = column![type_picker, fields].spacing(10);

    container(col).padding([12, 14]).width(Length::Fill).into()
}

fn oauth2_fields<'a>(tab: &'a RequestTabState, vars: &Vars<'a>) -> Element<'a, Message> {
    let oauth2 = &tab.oauth2;
    let input = |label, placeholder, field| {
        labeled_input(
            vars,
            label,
            placeholder,
            oauth2_value(oauth2, field),
            move |s| Message::Request(RequestMsg::OAuth2Edited(field, s)),
        )
    };
    let mut fields = column![
        row![
            field_label("Grant"),
            pick_list(
                GRANTS,
                choice(GRANTS, oauth2.grant.as_str()),
                |c: Choice| Message::Request(RequestMsg::OAuth2GrantChanged(c.id.to_owned()))
            )
            .text_size(TEXT_SM)
            .padding([5, 10])
            .style(styles::pick_list)
            .width(180),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(6);
    if oauth2.grant != OAuth2Grant::Manual {
        fields = fields
            .push(input(
                "Token URL",
                "Where the access token is requested",
                OAuth2Field::TokenUrl,
            ))
            .push(input("Client ID", "Client ID", OAuth2Field::ClientId))
            .push(input(
                "Client secret",
                "Client secret",
                OAuth2Field::ClientSecret,
            ))
            .push(input("Scope", "Space-separated scopes", OAuth2Field::Scope));
    }
    if oauth2.grant == OAuth2Grant::Password {
        fields = fields
            .push(input("Username", "Username", OAuth2Field::Username))
            .push(input("Password", "Password", OAuth2Field::Password));
    }
    fields = fields
        .push(input(
            "Access token",
            "Paste a token or get one below",
            OAuth2Field::AccessToken,
        ))
        .push(input("Header prefix", "Bearer", OAuth2Field::HeaderPrefix));
    if oauth2.grant != OAuth2Grant::Manual {
        let fetching = tab.token_fetch == TokenFetch::Fetching;
        let get = button(
            text(if fetching {
                "Getting token…"
            } else {
                "Get token"
            })
            .size(TEXT_SM),
        )
        .on_press_maybe((!fetching).then_some(Message::Request(RequestMsg::FetchOAuth2Token)))
        .style(styles::ghost_button)
        .padding([5, 10]);
        let status: Element<Message> = match &tab.token_fetch {
            TokenFetch::Idle | TokenFetch::Fetching => Space::new().into(),
            TokenFetch::Done => text("Token received")
                .size(TEXT_CAPTION)
                .color(Palette::text_muted())
                .into(),
            TokenFetch::Failed(error) => text(error.as_str())
                .size(TEXT_CAPTION)
                .color(Palette::error())
                .into(),
        };
        fields = fields.push(
            row![Space::new().width(LABEL_WIDTH), get, status]
                .spacing(8)
                .align_y(Alignment::Center),
        );
    }
    fields
        .push(hint("Sent as  Authorization: <prefix> <access token>"))
        .into()
}

fn oauth2_value(oauth2: &OAuth2Auth, field: OAuth2Field) -> &str {
    match field {
        OAuth2Field::AccessToken => &oauth2.access_token,
        OAuth2Field::HeaderPrefix => &oauth2.header_prefix,
        OAuth2Field::TokenUrl => &oauth2.token_url,
        OAuth2Field::ClientId => &oauth2.client_id,
        OAuth2Field::ClientSecret => &oauth2.client_secret,
        OAuth2Field::Scope => &oauth2.scope,
        OAuth2Field::Username => &oauth2.username,
        OAuth2Field::Password => &oauth2.password,
    }
}

fn inherit_notice() -> Element<'static, Message> {
    container(
        column![
            icons::lock().size(20).color(Palette::text_subtle()),
            Space::new().height(crate::ui::theme::SPACE_XS),
            text("This request uses the auth of its folder or collection")
                .size(TEXT_MD)
                .color(Palette::text_muted()),
            text("Change it from Auth… in the collection's or folder's menu. A request that isn't saved yet sends no auth.")
                .size(TEXT_CAPTION)
                .color(Palette::text_subtle())
                .align_x(Alignment::Center),
        ]
        .spacing(4)
        .max_width(420)
        .align_x(Alignment::Center),
    )
    .padding([24, 8])
    .center_x(Length::Fill)
    .into()
}

/// The "No Auth" state: a short explanation instead of a blank panel.
fn no_auth() -> Element<'static, Message> {
    container(
        column![
            icons::lock().size(20).color(Palette::text_subtle()),
            Space::new().height(crate::ui::theme::SPACE_XS),
            text("This request does not use authorization")
                .size(TEXT_MD)
                .color(Palette::text_muted()),
            text("Pick a type above to add a bearer token, basic auth, an API key, a signed JWT, OAuth 2.0 or a cookie.")
                .size(TEXT_CAPTION)
                .color(Palette::text_subtle())
                .align_x(Alignment::Center),
        ]
        .spacing(4)
        .max_width(420)
        .align_x(Alignment::Center),
    )
    .padding([24, 8])
    .center_x(Length::Fill)
    .into()
}

fn field_label(label: &'static str) -> Element<'static, Message> {
    text(label)
        .size(TEXT_SM)
        .color(Palette::text_muted())
        .width(LABEL_WIDTH)
        .into()
}

fn hint(message: &'static str) -> Element<'static, Message> {
    row![
        Space::new().width(LABEL_WIDTH),
        text(message)
            .size(TEXT_CAPTION)
            .color(Palette::text_subtle()),
    ]
    .spacing(8)
    .into()
}

fn labeled_input<'a>(
    vars: &Vars<'a>,
    label: &'static str,
    placeholder: &'static str,
    value: &'a str,
    on_input: impl Fn(String) -> Message + 'a,
) -> Element<'a, Message> {
    labeled_input_secure(vars, label, placeholder, value, false, on_input)
}

fn labeled_input_secure<'a>(
    vars: &Vars<'a>,
    label: &'static str,
    placeholder: &'static str,
    value: &'a str,
    secure: bool,
    on_input: impl Fn(String) -> Message + 'a,
) -> Element<'a, Message> {
    let overdraw = Overdraw::default();
    let hidden = overdraw.clone();
    let input = text_input(placeholder, value)
        .on_input(on_input)
        .secure(secure)
        .size(TEXT_SM)
        .padding([6, 10])
        .width(Length::Fill)
        .style(move |theme, status| {
            let mut style = styles::field_input(theme, status);
            if hidden.get() {
                style.value = iced::Color::TRANSPARENT;
            }
            style
        });
    let hovered = FieldText {
        value,
        font: None,
        size: TEXT_SM,
        pad_x: 10.0,
        scrolls: true,
        masked: secure,
        text_color: Palette::text(),
        overdraw: Some(overdraw),
        colors: Some(vars.colors.clone()),
    };
    row![
        field_label(label),
        vars.wrap(input, auth_field(label), hovered)
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}

#[cfg(test)]
mod tests {
    use super::{AUTH_TYPES, KEY_LOCATIONS};

    /// The pick list hands `Choice::id` to the parsers; every id must round-
    /// trip, or picking an entry would silently select something else.
    #[test]
    fn every_choice_id_round_trips_through_the_parsers() {
        for c in AUTH_TYPES {
            let parsed: crate::domain::request::AuthType = c.id.parse().unwrap();
            assert_eq!(parsed.as_str(), c.id, "{}", c.label);
        }
        for c in KEY_LOCATIONS {
            let parsed: crate::domain::request::ApiKeyLocation = c.id.parse().unwrap();
            assert_eq!(parsed.as_str(), c.id, "{}", c.label);
        }
    }
}
