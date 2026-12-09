//! 根视图：窗口框架、导航、页面分发、按需弹窗与提示。

pub mod chart;
pub mod components;
pub mod engines;
pub mod logs;
pub mod models;
pub mod overview;
pub mod settings;
pub mod setup;

use iced::widget::{
    Space, button, column, container, opaque, row, scrollable, stack, text, text_input,
};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Dialog, Message, PathTarget};
use crate::i18n::Locale;
use crate::model::{Page, Scope, Tone};
use crate::{icons, theme};

use components::{dot, secondary, small};

pub fn view(app: &App) -> Element<'_, Message> {
    let shell = column![
        row![
            sidebar(app),
            scrollable(page(app))
                .style(theme::scroll)
                .width(Length::Fill)
                .height(Length::Fill),
        ]
        .width(Length::Fill)
        .height(Length::Fill),
        status_bar(app),
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    let mut layers: Vec<Element<'_, Message>> = vec![shell.into()];

    if app.dialog.is_some() {
        layers.push(dialog_layer(app));
    }
    if let Some((message, _)) = &app.toast {
        layers.push(toast_layer(message));
    }

    container(stack(layers))
        .style(theme::canvas)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn page(app: &App) -> Element<'_, Message> {
    let content = match app.page {
        Page::Overview => overview::view(app),
        Page::Models => models::view(app),
        Page::Engines => engines::view(app),
        Page::Settings => settings::view(app),
        Page::Logs => logs::view(app),
        Page::Setup => setup::view(app),
    };

    container(content)
        .padding(Padding::from([18.0, 24.0]))
        .width(Length::Fill)
        .into()
}

fn sidebar(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let mut nav = column![].spacing(4);

    for (index, page) in Page::ALL.iter().enumerate() {
        if index == 0 {
            nav = nav.push(nav_group(lang.nav_workspace()));
        }
        if *page == Page::Settings {
            nav = nav.push(nav_group(lang.nav_system()));
        }
        nav = nav.push(nav_item(app, *page));
    }

    let brand = row![
        iced::widget::svg(iced::widget::svg::Handle::from_memory(icons::LOGO))
            .width(Length::Fixed(28.0))
            .height(Length::Fixed(32.0)),
        column![
            text(lang.app_name())
                .size(21.0)
                .font(crate::fonts::semibold())
                .color(theme::TEXT),
            text(lang.app_subtitle())
                .size(8.5)
                .font(crate::fonts::mono())
                .color(theme::SOFT),
        ]
        .spacing(2)
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .padding(Padding::from([0.0, 8.0]));

    container(
        column![
            brand,
            Space::new().height(Length::Fixed(14.0)),
            nav,
            Space::new().width(Length::Fill),
            components::divider(),
            column![
                row![
                    dot(theme::ACCENT),
                    text(lang.local_workstation())
                        .size(11.5)
                        .color(theme::MUTED)
                ]
                .spacing(7)
                .align_y(Alignment::Center),
                text(format!("Windows x64 · CLI v{}", app.cli_short_version()))
                    .size(10.0)
                    .font(crate::fonts::mono())
                    .color(theme::SOFT),
            ]
            .spacing(4),
        ]
        .padding(Padding::from([20.0, 12.0]))
        .height(Length::Fill),
    )
    .style(theme::sidebar)
    .width(Length::Fixed(208.0))
    .height(Length::Fill)
    .into()
}

fn nav_group<'a>(label: &'a str) -> Element<'a, Message> {
    container(
        text(label)
            .size(9.5)
            .font(crate::fonts::mono())
            .color(theme::SOFT),
    )
    .padding(Padding {
        top: 10.0,
        right: 12.0,
        bottom: 4.0,
        left: 12.0,
    })
    .into()
}

fn nav_item<'a>(app: &App, page: Page) -> Element<'a, Message> {
    let lang = app.lang();
    let label = match page {
        Page::Overview => lang.nav_overview(),
        Page::Models => lang.nav_models(),
        Page::Engines => lang.nav_engines(),
        Page::Settings => lang.nav_settings(),
        Page::Logs => lang.nav_logs(),
        Page::Setup => lang.nav_setup(),
    };
    let active = app.page == page;

    button(
        row![
            iced::widget::svg(iced::widget::svg::Handle::from_memory(page.icon()))
                .width(Length::Fixed(17.0))
                .height(Length::Fixed(17.0)),
            text(label).size(13.0).color(if active {
                iced::Color::from_rgb8(0xCB, 0xF7, 0xE2)
            } else {
                iced::Color::from_rgb8(0xB8, 0xC5, 0xCF)
            }),
        ]
        .spacing(11)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(Padding::from([8.0, 10.0]))
    .style(theme::nav(active))
    .on_press(Message::Navigate(page))
    .into()
}

fn status_bar(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let state_text = match app.phase {
        crate::model::ServicePhase::Ready => lang.service_ready(),
        crate::model::ServicePhase::Starting => lang.service_starting(),
        crate::model::ServicePhase::Stopping => lang.service_stopping(),
        crate::model::ServicePhase::Stopped => lang.service_stopped(),
        crate::model::ServicePhase::External => lang.service_external(),
        crate::model::ServicePhase::NotConfigured => lang.service_not_configured(),
        crate::model::ServicePhase::Unready => lang.service_unready(),
        crate::model::ServicePhase::Unknown => lang.service_unknown(),
    };

    container(
        row![
            row![
                dot(components::tone_color(app.phase.tone())),
                text(state_text).size(11.0).color(theme::MUTED),
                text("·").size(11.0).color(theme::SOFT),
                text(
                    lang.statusbar_cli()
                        .replace("0.2.29", &app.cli_short_version())
                )
                .size(11.0)
                .color(theme::SOFT),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            Space::new().width(Length::Fill),
            text(lang.statusbar_hint()).size(11.0).color(theme::SOFT),
        ]
        .padding(Padding::from([0.0, 14.0]))
        .height(Length::Fill)
        .align_y(Alignment::Center),
    )
    .style(theme::status_bar)
    .height(Length::Fixed(26.0))
    .width(Length::Fill)
    .into()
}

fn dialog_layer(app: &App) -> Element<'_, Message> {
    let card: Element<'_, Message> = match app.dialog.as_ref().expect("dialog checked") {
        Dialog::Connect => connect_dialog(app),
        Dialog::ConfirmLan { profile } => confirm_lan_dialog(app, *profile),
        Dialog::RemoveArg { .. } => confirm_remove_arg_dialog(app),
        Dialog::RemoveProfile => confirm_remove_profile_dialog(app),
        Dialog::RemoveEngine { engine } => confirm_remove_engine_dialog(app, engine),
        Dialog::ImportGguf => import_dialog(app),
    };

    opaque(
        container(card)
            .style(theme::backdrop)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .padding(40),
    )
}

fn dialog_card<'a>(
    title: &'a str,
    subtitle: Option<&'a str>,
    body: Element<'a, Message>,
) -> Element<'a, Message> {
    let mut head = row![
        column![
            text(title)
                .size(19.0)
                .font(crate::fonts::semibold())
                .color(theme::TEXT),
        ],
        Space::new().width(Length::Fill),
        small("×", Message::CloseDialog),
    ]
    .align_y(Alignment::Start);

    if let Some(subtitle) = subtitle {
        head = row![
            column![
                text(title)
                    .size(19.0)
                    .font(crate::fonts::semibold())
                    .color(theme::TEXT),
                text(subtitle).size(11.0).color(theme::SOFT),
            ]
            .spacing(3),
            Space::new().width(Length::Fill),
            small("×", Message::CloseDialog),
        ]
        .align_y(Alignment::Start);
    }

    container(column![head, body].spacing(14))
        .style(theme::dialog)
        .padding(22)
        .width(Length::Fixed(560.0))
        .into()
}

fn conn_row<'a>(
    label: &'static str,
    value: String,
    action: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let mut line = row![
        text(label)
            .size(10.0)
            .font(crate::fonts::mono())
            .color(theme::SOFT)
            .width(Length::Fixed(76.0)),
        text(value)
            .size(12.5)
            .font(crate::fonts::mono())
            .color(theme::TEXT),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if let Some(action) = action {
        line = line.push(Space::new().width(Length::Fill)).push(action);
    }

    column![line, components::divider()]
        .padding(Padding::from([8.0, 0.0]))
        .into()
}

fn connect_dialog(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let profile = app
        .running_profile()
        .or_else(|| Some(app.selected_profile()))
        .expect("at least one profile");
    let key = if app.service_api_key.trim().is_empty() {
        lang.connect_not_set().to_owned()
    } else {
        "sk-••••••••••••".to_owned()
    };

    let auth_line = if app.service_api_key.trim().is_empty() {
        String::new()
    } else {
        "  -H \"Authorization: Bearer %STRATA_API_KEY%\" ^\n".to_owned()
    };
    let sample = format!(
        "curl {} ^\n{}  -H \"Content-Type: application/json\" ^\n  -d \"{{\\\"model\\\":\\\"{}\\\",\\\"messages\\\":[{{\\\"role\\\":\\\"user\\\",\\\"content\\\":\\\"hi\\\"}}]}}\"",
        format!(
            "{}/chat/completions",
            app.client_base_url()
                .unwrap_or_else(|| profile.client_url())
        ),
        auth_line,
        profile.model_id()
    );

    let lan_row: Element<'_, Message> = if profile.scope == Scope::Lan {
        match crate::platform::lan_ipv4() {
            Some(ip) => {
                let lan_url = format!("http://{ip}:{}/v1", profile.port);
                conn_row(
                    lang.connect_lan_url(),
                    lan_url.clone(),
                    Some(small(lang.action_copy(), Message::CopyText(lan_url))),
                )
            }
            None => conn_row(
                lang.connect_lan_url(),
                lang.connect_lan_unavailable().to_owned(),
                None,
            ),
        }
    } else {
        Space::new().height(Length::Fixed(0.0)).into()
    };

    let body = column![
        components::badge(
            match app.phase {
                crate::model::ServicePhase::Ready => lang.service_ready(),
                crate::model::ServicePhase::Unready => lang.service_unready(),
                _ => lang.label_unknown(),
            },
            match app.phase {
                crate::model::ServicePhase::Ready => Tone::Success,
                crate::model::ServicePhase::Unready => Tone::Warning,
                _ => Tone::Neutral,
            }
        ),
        conn_row(
            lang.connect_model_id(),
            profile.model_id(),
            Some(small(
                lang.action_copy(),
                Message::CopyText(profile.model_id())
            )),
        ),
        conn_row(
            lang.connect_base_url(),
            app.client_base_url()
                .unwrap_or_else(|| profile.client_url()),
            Some(small(
                lang.action_copy(),
                Message::CopyText(
                    app.client_base_url()
                        .unwrap_or_else(|| profile.client_url()),
                ),
            )),
        ),
        lan_row,
        conn_row(lang.connect_key(), key, None),
        text(lang.connect_sample()).size(11.0).color(theme::SOFT),
        container(
            text(sample.clone())
                .size(11.5)
                .font(crate::fonts::mono())
                .color(iced::Color::from_rgb8(0xBD, 0xE8, 0xC7)),
        )
        .style(theme::readout)
        .padding(12),
        text(lang.connect_note()).size(11.0).color(theme::SOFT),
        row![
            Space::new().width(Length::Fill),
            secondary(lang.action_close(), Message::CloseDialog),
            components::primary(lang.action_copy_command(), Message::CopyText(sample)),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(12);

    dialog_card(lang.connect_title(), None, body.into())
}

fn confirm_lan_dialog(app: &App, profile: usize) -> Element<'_, Message> {
    let lang = app.lang();
    let has_token = app
        .profiles
        .get(profile)
        .map(|p| !p.api_key.trim().is_empty())
        .unwrap_or(false);

    let body = column![
        text(lang.lan_body()).size(12.5).color(theme::MUTED),
        row![
            text(lang.lan_scope()).size(12.0).color(theme::SOFT),
            components::badge(
                if has_token {
                    "0.0.0.0 · Token ✓"
                } else {
                    "0.0.0.0 · Token 缺失"
                },
                if has_token {
                    Tone::Success
                } else {
                    Tone::Warning
                },
            ),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
        row![
            Space::new().width(Length::Fill),
            secondary(lang.action_cancel(), Message::CloseDialog),
            components::primary(lang.confirm_start(), Message::StartConfirmed(profile)),
        ]
        .spacing(8),
    ]
    .spacing(14);

    dialog_card(lang.lan_title(), None, body.into())
}

fn confirm_remove_arg_dialog(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let body = column![
        text(lang.remove_arg_body()).size(12.5).color(theme::MUTED),
        row![
            Space::new().width(Length::Fill),
            secondary(lang.action_cancel(), Message::CloseDialog),
            components::danger(lang.action_remove(), Message::ConfirmRemoveArg),
        ]
        .spacing(8),
    ]
    .spacing(14);

    dialog_card(lang.remove_arg_title(), None, body.into())
}

fn confirm_remove_profile_dialog(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let body = column![
        text(lang.remove_profile_body())
            .size(12.5)
            .color(theme::MUTED),
        row![
            Space::new().width(Length::Fill),
            secondary(lang.action_cancel(), Message::CloseDialog),
            components::danger(lang.action_remove(), Message::ConfirmRemoveProfile),
        ]
        .spacing(8),
    ]
    .spacing(14);

    dialog_card(lang.remove_profile_title(), None, body.into())
}

fn confirm_remove_engine_dialog<'a>(app: &App, engine: &'a str) -> Element<'a, Message> {
    let lang = app.lang();
    let body = column![
        text(format!(
            "删除引擎版本 {engine}？正在使用或唯一可回滚的版本会被 CLI 拒绝。"
        ))
        .size(12.5)
        .color(theme::MUTED),
        row![
            Space::new().width(Length::Fill),
            secondary(lang.action_cancel(), Message::CloseDialog),
            components::danger(lang.action_remove(), Message::ConfirmRemoveEngine),
        ]
        .spacing(8),
    ]
    .spacing(14);

    dialog_card(lang.delete_old(), None, body.into())
}

fn import_dialog(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let body = column![
        text(lang.import_body()).size(12.5).color(theme::MUTED),
        components::field(
            lang.import_path(),
            row![
                text_input("D:\\Models\\Qwen3-8B-Q4_K_M.gguf", &app.import_path)
                    .on_input(Message::ImportPath)
                    .padding(8)
                    .size(12.0)
                    .font(crate::fonts::mono())
                    .width(Length::Fill),
                small(
                    lang.action_choose_file(),
                    Message::PickPath(PathTarget::ImportGguf)
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ),
        row![
            components::badge(lang.import_pending(), Tone::Warning),
            Space::new().width(Length::Fill),
            secondary(lang.action_cancel(), Message::CloseDialog),
            components::primary(lang.import_action(), Message::ConfirmImport),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(14);

    dialog_card(lang.import_title(), None, body.into())
}

fn toast_layer(message: &str) -> Element<'_, Message> {
    container(
        container(text(message).size(12.5).color(theme::TEXT))
            .style(theme::toast)
            .padding(Padding::from([9.0, 16.0])),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .align_x(Alignment::Center)
    .align_y(iced::Bottom)
    .padding(Padding {
        top: 0.0,
        right: 0.0,
        bottom: 28.0,
        left: 0.0,
    })
    .into()
}

/// 让页面头部右侧的语言切换保持一致的点击区域。
pub fn locale_toggle<'a>(app: &App) -> Element<'a, Message> {
    let label = match app.locale {
        Locale::Zh => "EN",
        Locale::En => "中文",
    };
    button(text(label).size(11.0).color(theme::MUTED))
        .padding(Padding::from([4.0, 8.0]))
        .style(theme::secondary())
        .on_press(Message::ToggleLocale)
        .into()
}
