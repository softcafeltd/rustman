use iced::widget::{Space, checkbox, column, pick_list, row};
use iced::{Alignment, Element, Length};
use rustman_core::domain::mqtt::{MqttMessage, MqttSubscription, MqttVersion, PayloadFormat, Qos};

use super::{Form, editor, heading, hint, input, labelled, problem, tick};
use crate::message::{LiveMsg, Message, MessageEdit, MqttEdit};
use crate::state::tabs::RequestTabState;
use crate::ui::components::button::{Size, Variant, button};
use crate::ui::components::icon_button::{IconSize, icon_button};
use crate::ui::components::kv_table::checkbox_style;
use crate::ui::components::tooltip;
use crate::ui::icons;
use crate::ui::styles;
use crate::ui::theme::{ICON_MD, SPACE_MD, SPACE_XS, TEXT_SM, Tokens};

fn send(edit: MqttEdit) -> Message {
    Message::Live(LiveMsg::Mqtt(edit))
}

pub(super) fn form<'a>(tab: &'a RequestTabState, t: &'a Tokens) -> Form<'a> {
    Form {
        connection: connection(tab, t),
        compose: compose(tab, t),
    }
}

fn connection<'a>(tab: &'a RequestTabState, t: &'a Tokens) -> Element<'a, Message> {
    let options = &tab.protocol_options.mqtt;
    let version = choice(&MqttVersion::ALL, options.version, |version| {
        send(MqttEdit::VersionSelected(version))
    });
    let keep_alive = if options.keep_alive == 0 {
        String::new()
    } else {
        options.keep_alive.to_string()
    };
    let password = input(
        "",
        &options.password,
        |typed| send(MqttEdit::Password(typed)),
        t,
    )
    .secure(!options.password.contains("{{"));
    let mut form = column![
        heading("Connection", t),
        labelled("Version", version, t),
        labelled(
            "Client id",
            input(
                "Made up for each connection",
                &options.client_id,
                |typed| send(MqttEdit::ClientId(typed)),
                t,
            ),
            t,
        ),
        labelled(
            "User name",
            input(
                "",
                &options.username,
                |typed| send(MqttEdit::Username(typed)),
                t
            ),
            t,
        ),
        labelled("Password", password, t),
        labelled(
            "Keep alive (s)",
            input(
                "Never ping",
                &keep_alive,
                |typed| send(MqttEdit::KeepAlive(typed)),
                t
            ),
            t,
        ),
        tick(
            "Start with a clean session",
            options.clean_session,
            |is_clean| send(MqttEdit::CleanSession(is_clean)),
            t,
        ),
        tick(
            "Leave a last will",
            options.will.is_some(),
            |is_on| send(MqttEdit::WillToggled(is_on)),
            t,
        ),
    ]
    .spacing(SPACE_MD);
    if let Some(will) = &options.will {
        form = form
            .push(hint(
                "The broker publishes this when the connection breaks.",
                t,
            ))
            .push(message(will, &tab.live.will, MqttEdit::Will, t));
    }
    form.into()
}

fn compose<'a>(tab: &'a RequestTabState, t: &'a Tokens) -> Element<'a, Message> {
    let options = &tab.protocol_options.mqtt;
    let rows = options
        .subscriptions
        .iter()
        .enumerate()
        .map(|(index, subscription)| subscription_row(index, subscription, t));
    let is_connected = tab
        .live
        .session
        .as_ref()
        .is_some_and(|session| session.handle.is_some());
    let words = if is_connected {
        "Tick a topic, or press Enter in it, to subscribe at once."
    } else {
        "Ticked topics are subscribed to on connecting. + matches one level, # all that follow."
    };
    let publish = button(t, "Publish", Variant::Primary, Size::Compact)
        .on_press_maybe(is_connected.then(|| send(MqttEdit::Published)));
    column![
        heading("Subscriptions", t),
        column(rows).spacing(SPACE_XS),
        row![
            button(t, "Add topic", Variant::Secondary, Size::Compact)
                .on_press(send(MqttEdit::SubscriptionAdded)),
            hint(words, t),
        ]
        .spacing(SPACE_MD)
        .align_y(Alignment::Center),
        Space::new().height(SPACE_XS),
        heading("Publish", t),
        message(&options.publish, &tab.live.payload, MqttEdit::Publish, t),
        row![Space::new().width(Length::Fill), publish],
    ]
    .push(problem(&tab.live, t))
    .spacing(SPACE_MD)
    .into()
}

fn subscription_row<'a>(
    index: usize,
    subscription: &'a MqttSubscription,
    t: &'a Tokens,
) -> Element<'a, Message> {
    let remove = icon_button(t, icons::close(), IconSize::Small)
        .on_press(send(MqttEdit::SubscriptionRemoved(index)));
    row![
        checkbox(subscription.enabled)
            .on_toggle(move |_| send(MqttEdit::SubscriptionToggled(index)))
            .size(ICON_MD)
            .style(move |_: &iced::Theme, status| checkbox_style(t, status)),
        input(
            "sensors/+/temperature",
            &subscription.filter,
            move |typed| send(MqttEdit::SubscriptionFilter(index, typed)),
            t,
        )
        .on_submit(send(MqttEdit::SubscriptionSubmitted(index))),
        choice(&Qos::ALL, subscription.qos, move |qos| send(
            MqttEdit::SubscriptionQos(index, qos)
        )),
        tooltip::tooltip(t, remove, "Remove", None),
    ]
    .spacing(SPACE_MD)
    .align_y(Alignment::Center)
    .into()
}

fn message<'a>(
    shown: &'a MqttMessage,
    payload: &'a iced::widget::text_editor::Content,
    wrap: fn(MessageEdit) -> MqttEdit,
    t: &'a Tokens,
) -> Element<'a, Message> {
    let edited = move |edit| send(wrap(edit));
    column![
        labelled(
            "Topic",
            input(
                "sensors/kitchen/temperature",
                &shown.topic,
                move |typed| edited(MessageEdit::Topic(typed)),
                t,
            ),
            t,
        ),
        editor(
            "Payload",
            "",
            payload,
            move |action| edited(MessageEdit::Payload(action)),
            t,
        ),
        row![
            choice(&PayloadFormat::ALL, shown.format, move |format| edited(
                MessageEdit::FormatSelected(format)
            )),
            choice(&Qos::ALL, shown.qos, move |qos| edited(
                MessageEdit::QosSelected(qos)
            )),
            tick(
                "Retain",
                shown.retain,
                move |retain| edited(MessageEdit::Retain(retain)),
                t,
            ),
        ]
        .spacing(SPACE_MD)
        .align_y(Alignment::Center),
    ]
    .spacing(SPACE_MD)
    .into()
}

fn choice<'a, T: Copy + PartialEq + std::fmt::Display + 'static>(
    all: &'static [T],
    chosen: T,
    selected: impl Fn(T) -> Message + 'a,
) -> Element<'a, Message> {
    pick_list(all, Some(chosen), selected)
        .text_size(TEXT_SM)
        .padding([SPACE_XS, SPACE_MD])
        .style(styles::pick_list)
        .into()
}
