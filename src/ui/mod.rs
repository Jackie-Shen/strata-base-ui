//! 根视图：窗口框架、导航、页面分发、按需弹窗与提示。

pub mod chart;
pub mod components;
pub mod engines;
pub mod logs;
pub mod models;
pub mod overview;
pub mod settings;

use iced::widget::{
    Space, button, canvas, column, container, keyed_column, opaque, progress_bar, row, scrollable,
    stack, text,
};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Dialog, DownloadState, Message, StepState, TaskProgress};
use crate::i18n::Locale;
use crate::model::{EngineState, Page, Scope, Tone};
use crate::{icons, theme};

use components::{badge, dot, secondary, small};

pub fn view(app: &App) -> Element<'_, Message> {
    let page_content = keyed_column![(
        app.page,
        scrollable(page(app))
            .style(theme::scroll)
            .width(Length::Fill)
            .height(Length::Fill)
    )]
    .width(Length::Fill)
    .height(Length::Fill);
    let mut viewport = stack![page_content];
    if !app.tasks.is_empty() {
        viewport = viewport.push(task_overlay(app));
    }
    let workspace = column![page_header(app), viewport]
        .width(Length::Fill)
        .height(Length::Fill);

    let shell = column![
        row![
            sidebar(app),
            container(Space::new())
                .width(Length::Fixed(1.0))
                .height(Length::Fill)
                .style(theme::hairline),
            workspace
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
    };

    container(container(content).width(Length::Fill).max_width(1280))
        .padding(Padding::from([16.0, 24.0]))
        .center_x(Length::Fill)
        .width(Length::Fill)
        .into()
}

fn page_header(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let (eyebrow, title, description) = match app.page {
        Page::Overview => (lang.overview_eyebrow(), lang.overview_title(), None),
        Page::Models => (
            lang.models_eyebrow(),
            lang.models_title(),
            Some(lang.models_desc()),
        ),
        Page::Engines => (
            lang.engines_eyebrow(),
            lang.engines_title(),
            Some(lang.engines_desc()),
        ),
        Page::Settings => (
            lang.settings_eyebrow(),
            lang.settings_title(),
            Some(lang.settings_desc()),
        ),
        Page::Logs => (
            lang.logs_eyebrow(),
            lang.logs_title(),
            Some(lang.logs_desc()),
        ),
    };
    let mut heading = column![components::kicker(eyebrow), theme::h1(title)]
        .spacing(3)
        .width(Length::Fill);
    if let Some(description) = description {
        heading = heading.push(text(description).size(12).color(theme::MUTED));
    }

    let actions = match app.page {
        Page::Overview => Some(overview::header_action(app)),
        Page::Models => Some(components::small_icon_maybe(
            icons::REFRESH,
            lang.action_refresh(),
            (!app.engine_busy).then_some(Message::RefreshEngines),
        )),
        Page::Engines => Some(components::small_icon_maybe(
            icons::REFRESH,
            if app.checking_updates {
                lang.checking_updates()
            } else {
                lang.action_check_update()
            },
            (!app.engine_busy && !app.checking_updates).then_some(Message::CheckUpdates),
        )),
        Page::Settings => Some(small(lang.restore_defaults(), Message::RestoreDefaults)),
        _ => None,
    };

    let mut header = row![heading, locale_toggle(app)]
        .align_y(Alignment::Center)
        .spacing(8);
    if let Some(actions) = actions {
        header = header.push(actions);
    }
    column![
        container(container(header).width(Length::Fill).max_width(1280))
            .padding(Padding::from([16.0, 24.0]))
            .center_x(Length::Fill),
        components::divider(),
    ]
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
        container(
            iced::widget::svg(iced::widget::svg::Handle::from_memory(icons::LOGO))
                .width(Length::Fixed(26.0))
                .height(Length::Fixed(29.0)),
        )
        .style(|_| container::Style {
            background: Some(iced::Background::Color(iced::Color::from_rgb8(
                0x26, 0x3C, 0x38,
            ))),
            border: iced::Border {
                color: iced::Color::from_rgb8(0x42, 0x60, 0x54),
                width: 1.0,
                radius: 10.0.into(),
            },
            ..container::Style::default()
        })
        .padding(6),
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
            Space::new().height(Length::Fill),
            components::divider(),
            column![
                row![
                    dot(if app.cli.is_some() {
                        theme::ACCENT
                    } else {
                        theme::SOFT
                    }),
                    text(lang.local_workstation())
                        .size(11.5)
                        .color(theme::MUTED)
                ]
                .spacing(7)
                .align_y(Alignment::Center),
                text(if app.cli.is_some() {
                    format!("Windows x64 · Strata v{}", app.cli_short_version())
                } else {
                    "Windows x64".to_owned()
                })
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
    .width(Length::Fixed(if app.settings.window_width < 1060.0 {
        156.0
    } else {
        192.0
    }))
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
    };
    let active = app.page == page;

    // 选中态除了底色和文字，再加一条左侧指示条；图标随状态着色。
    let indicator = container(Space::new())
        .width(Length::Fixed(3.0))
        .height(Length::Fixed(16.0))
        .style(move |_| container::Style {
            background: Some(iced::Background::Color(if active {
                theme::ACCENT
            } else {
                iced::Color::TRANSPARENT
            })),
            border: iced::Border {
                radius: 2.0.into(),
                ..iced::Border::default()
            },
            ..container::Style::default()
        });

    let content = row![
        indicator,
        row![
            components::icon(
                page.icon(),
                17.0,
                if active {
                    iced::Color::from_rgb8(0x7F, 0xE3, 0xBC)
                } else {
                    iced::Color::from_rgb8(0xA9, 0xB8, 0xC3)
                },
            ),
            text(label).size(13.0).color(if active {
                iced::Color::from_rgb8(0xCB, 0xF7, 0xE2)
            } else {
                iced::Color::from_rgb8(0xB8, 0xC5, 0xCF)
            }),
        ]
        .spacing(11)
        .align_y(Alignment::Center),
    ]
    .spacing(9)
    .align_y(Alignment::Center);

    button(container(content).padding(Padding::from([8.0, 10.0])))
        .padding(0)
        .width(Length::Fill)
        .style(theme::nav(active))
        .on_press(Message::Navigate(page))
        .into()
}

fn status_bar(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let state_text = phase_label(&lang, app.phase);
    let page_text = match app.page {
        Page::Overview => lang.nav_overview(),
        Page::Models => lang.nav_models(),
        Page::Engines => lang.nav_engines(),
        Page::Settings => lang.nav_settings(),
        Page::Logs => lang.nav_logs(),
    };

    container(
        row![
            row![
                dot(components::tone_color(app.phase.tone())),
                text(lang.local_workstation())
                    .size(11.0)
                    .color(theme::MUTED),
                text("｜").size(11.0).color(theme::SOFT),
                text(page_text).size(11.0).color(theme::TEXT),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            Space::new().width(Length::Fill),
            text(format!("{state_text} · Windows x64"))
                .size(11.0)
                .color(theme::SOFT),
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

fn phase_label(lang: &crate::i18n::Lang, phase: crate::model::ServicePhase) -> &'static str {
    use crate::model::ServicePhase::*;
    match phase {
        Ready => lang.service_ready(),
        Starting => lang.service_starting(),
        Stopping => lang.service_stopping(),
        Stopped => lang.service_stopped(),
        External => lang.service_external(),
        NotConfigured => lang.service_not_configured(),
        Unready => lang.service_unready(),
        Unknown => lang.service_unknown(),
    }
}

fn dialog_layer(app: &App) -> Element<'_, Message> {
    let card: Element<'_, Message> = match app.dialog.as_ref().expect("dialog checked") {
        Dialog::Connect => connect_dialog(app),
        Dialog::ConfirmLan { profile } => confirm_lan_dialog(app, *profile),
        Dialog::RemoveArg { .. } => confirm_remove_arg_dialog(app),
        Dialog::RemoveProfile => confirm_remove_profile_dialog(app),
        Dialog::RemoveEngine { engine } => confirm_remove_engine_dialog(app, engine),
        Dialog::History => history_dialog(app),
        Dialog::UpdatePlan => update_plan_dialog(app),
        Dialog::Download => download_dialog(app),
        Dialog::CloseConfirm => close_confirm_dialog(app),
    };

    opaque(
        container(scrollable(card).style(theme::scroll))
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
    close_tip: &'a str,
    body: Element<'a, Message>,
) -> Element<'a, Message> {
    let mut heading = column![
        text(title)
            .size(19.0)
            .font(crate::fonts::semibold())
            .color(theme::TEXT)
    ]
    .spacing(3)
    .width(Length::Fill);
    if let Some(subtitle) = subtitle {
        heading = heading.push(text(subtitle).size(11.0).color(theme::SOFT));
    }

    let head = row![
        heading,
        components::icon_button(icons::CLOSE, close_tip, Message::CloseDialog),
    ]
    .spacing(12)
    .align_y(Alignment::Start);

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
            .color(theme::TEXT)
            .width(Length::Fill)
            .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if let Some(action) = action {
        line = line.push(action);
    }

    column![line, components::divider()]
        .padding(Padding::from([8.0, 0.0]))
        .into()
}

fn connect_dialog(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let Some(base_url) = app.client_base_url() else {
        return dialog_card(
            lang.connect_title(),
            None,
            lang.action_close(),
            text(phase_label(&lang, app.phase))
                .size(13)
                .color(theme::MUTED)
                .into(),
        );
    };
    let profile = app
        .runtime_profile()
        .unwrap_or_else(|| app.selected_profile());
    let configured = !app.service_api_key.trim().is_empty();
    let key = if !configured {
        lang.connect_not_set().to_owned()
    } else if app.show_key {
        app.service_api_key.clone()
    } else {
        "sk-••••••••••••".to_owned()
    };

    let auth_line = if app.service_api_key.trim().is_empty() {
        String::new()
    } else {
        "  -H \"Authorization: Bearer %STRATA_API_KEY%\" ^\n".to_owned()
    };
    let model_id = profile.model_id();
    let sample = format!(
        "curl {base_url}/chat/completions ^\n{auth_line}  -H \"Content-Type: application/json\" ^\n  -d \"{{\\\"model\\\":\\\"{model_id}\\\",\\\"messages\\\":[{{\\\"role\\\":\\\"user\\\",\\\"content\\\":\\\"hi\\\"}}]}}\"",
    );

    let lan_row: Element<'_, Message> = if profile.scope == Scope::Lan {
        match &app.connect_lan_ip {
            Some(ip) => {
                let lan_url = format!("http://{ip}:{}/v1", profile.port);
                conn_row(
                    lang.connect_lan_url(),
                    lan_url.clone(),
                    Some(components::small_icon(
                        icons::COPY,
                        lang.action_copy(),
                        Message::CopyText(lan_url),
                    )),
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

    let status = components::badge(phase_label(&lang, app.phase), app.phase.tone());
    let scope = components::badge(
        if profile.scope == Scope::Lan {
            lang.label_lan()
        } else {
            lang.label_local_only()
        },
        if profile.scope == Scope::Lan {
            Tone::Warning
        } else {
            Tone::Neutral
        },
    );

    let key_action = configured.then(|| {
        components::small_icon(
            icons::EYE,
            if app.show_key {
                lang.connect_hide_key()
            } else {
                lang.connect_show_key()
            },
            Message::ToggleKeyVisibility,
        )
    });

    let body = column![
        row![status, Space::new().width(Length::Fill), scope]
            .spacing(8)
            .align_y(Alignment::Center),
        text(lang.connect_desc()).size(11.5).color(theme::MUTED),
        conn_row(
            lang.connect_base_url(),
            base_url.clone(),
            Some(components::small_icon(
                icons::COPY,
                lang.action_copy(),
                Message::CopyText(base_url),
            )),
        ),
        conn_row(
            lang.connect_model_id(),
            model_id.clone(),
            Some(components::small_icon(
                icons::COPY,
                lang.action_copy(),
                Message::CopyText(model_id),
            )),
        ),
        lan_row,
        conn_row(lang.connect_key(), key, key_action),
        text(lang.connect_sample()).size(11.0).color(theme::SOFT),
        container(
            text(sample.clone())
                .size(11.5)
                .font(crate::fonts::mono())
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
                .color(iced::Color::from_rgb8(0xBD, 0xE8, 0xC7)),
        )
        .style(theme::readout)
        .padding(12),
        text(lang.connect_note()).size(11.0).color(theme::SOFT),
        row![
            Space::new().width(Length::Fill),
            secondary(lang.action_close(), Message::CloseDialog),
            components::primary_icon(
                icons::COPY,
                lang.action_copy_command(),
                Message::CopyText(sample)
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(12);

    dialog_card(lang.connect_title(), None, lang.action_close(), body.into())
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
                    lang.lan_token_ok()
                } else {
                    lang.lan_token_none()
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

    dialog_card(lang.lan_title(), None, lang.action_close(), body.into())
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

    dialog_card(
        lang.remove_arg_title(),
        None,
        lang.action_close(),
        body.into(),
    )
}

fn close_confirm_dialog(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let mut actions = row![
        Space::new().width(Length::Fill),
        secondary(lang.action_cancel(), Message::CloseDialog),
    ]
    .spacing(8);
    // 托盘没起来时不要给出“最小化到托盘”，否则窗口会藏起来却找不回来。
    if app.tray_active {
        actions = actions.push(secondary(lang.close_to_tray(), Message::MinimizeToTray));
    }
    actions = actions.push(components::danger(lang.close_exit(), Message::RequestQuit));

    let body = column![
        text(if app.tray_active {
            lang.close_confirm_body()
        } else {
            lang.close_confirm_body_no_tray()
        })
        .size(12.5)
        .color(theme::MUTED),
        actions,
    ]
    .spacing(14);

    dialog_card(
        lang.close_confirm_title(),
        None,
        lang.action_close(),
        body.into(),
    )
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
            components::danger(lang.delete_profile(), Message::ConfirmRemoveProfile),
        ]
        .spacing(8),
    ]
    .spacing(14);

    dialog_card(
        lang.remove_profile_title(),
        None,
        lang.action_close(),
        body.into(),
    )
}

fn confirm_remove_engine_dialog<'a>(app: &App, engine: &'a str) -> Element<'a, Message> {
    let lang = app.lang();
    let body = column![
        text(format!(
            "{} {engine}？{}",
            lang.delete_old(),
            lang.remove_engine_body()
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

    dialog_card(lang.delete_old(), None, lang.action_close(), body.into())
}

fn history_dialog(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let family = app
        .engines
        .iter()
        .find(|family| family.component == "strata-engine")
        .or_else(|| app.engines.first());

    let mut list = column![].spacing(0);
    let mut count = 0;
    if let Some(family) = family {
        for version in &family.versions {
            if version.state == EngineState::Update {
                continue;
            }
            if count > 0 {
                list = list.push(components::divider());
            }
            count += 1;
            let tone = match version.state {
                EngineState::Active => Tone::Success,
                _ => Tone::Neutral,
            };
            let label = match version.state {
                EngineState::Active => lang.label_active(),
                _ => lang.label_retained(),
            };
            let actions: Element<'_, Message> = match version.state {
                EngineState::Active => components::small_icon(
                    icons::SHIELD,
                    lang.verify_files(),
                    Message::VerifyEngine(version.raw.clone()),
                )
                .into(),
                _ => row![
                    components::small_icon(
                        icons::RESTART,
                        lang.rollback_to(),
                        Message::UseEngine(version.raw.clone(), family.shared),
                    ),
                    components::small_icon(
                        icons::TRASH,
                        lang.delete_old(),
                        Message::RequestRemoveEngine(version.raw.clone()),
                    ),
                ]
                .spacing(6)
                .into(),
            };
            list = list.push(
                row![
                    column![
                        row![
                            text(&version.version)
                                .size(13.0)
                                .font(crate::fonts::mono())
                                .color(theme::TEXT),
                            badge(label, tone),
                            text(&version.size).size(10.5).color(theme::SOFT),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                        text(&version.detail).size(11.0).color(theme::MUTED),
                    ]
                    .spacing(3)
                    .width(Length::Fill),
                    actions,
                ]
                .spacing(10)
                .align_y(Alignment::Center)
                .padding(Padding::from([8.0, 0.0])),
            );
        }
    }

    // 更新源提供的最新版本（未安装时可直接从这里下载）。
    let offered = app
        .last_update_info
        .as_ref()
        .and_then(|info| {
            info.pointer("/engine/offered/version")
                .or_else(|| info.pointer("/control/offered"))
        })
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    if let Some(offered) = offered {
        let installed = family.is_some_and(|family| {
            family
                .versions
                .iter()
                .any(|version| version.version.contains(&offered))
        });
        if !installed {
            if count > 0 {
                list = list.push(components::divider());
            }
            count += 1;
            list = list.push(
                row![
                    column![
                        row![
                            text(offered.clone())
                                .size(13.0)
                                .font(crate::fonts::mono())
                                .color(theme::TEXT),
                            badge(lang.label_update_available(), Tone::Warning),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                        text(lang.update_source_hint())
                            .size(11.0)
                            .color(theme::MUTED),
                    ]
                    .spacing(3)
                    .width(Length::Fill),
                    components::primary_icon(
                        icons::DOWNLOAD,
                        lang.download_install(),
                        Message::InstallUpdate
                    ),
                ]
                .spacing(10)
                .align_y(Alignment::Center)
                .padding(Padding::from([8.0, 0.0])),
            );
        }
    }

    let content: Element<'_, Message> = if count == 0 {
        text(lang.history_empty())
            .size(12.0)
            .color(theme::SOFT)
            .into()
    } else {
        let height = (count as f32 * 56.0).clamp(96.0, 280.0);
        scrollable(list)
            .style(theme::scroll)
            .height(Length::Fixed(height))
            .into()
    };

    let body = column![
        text(lang.history_desc()).size(12.0).color(theme::MUTED),
        content,
        row![
            components::small_icon_maybe(
                icons::REFRESH,
                if app.checking_updates {
                    lang.checking_updates()
                } else {
                    lang.action_check_update()
                },
                (!app.engine_busy && !app.checking_updates).then_some(Message::CheckUpdates),
            ),
            Space::new().width(Length::Fill),
            secondary(lang.action_close(), Message::CloseDialog),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(12);

    dialog_card(
        lang.history_title(),
        Some(lang.updates_title()),
        lang.action_close(),
        body.into(),
    )
}

fn download_dialog(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let Some(job) = app.download.as_ref() else {
        return dialog_card(
            lang.download_title(),
            None,
            lang.action_close(),
            text("—").into(),
        );
    };

    let mut steps = column![].spacing(6);
    for step in &job.steps {
        let (color, mark) = match step.state {
            StepState::Done => (theme::ACCENT, "✓"),
            StepState::Running => (theme::BLUE, "•"),
            StepState::Failed => (theme::DANGER, "!"),
            StepState::Stopped => (theme::MUTED, "■"),
        };
        steps = steps.push(
            row![
                text(mark)
                    .size(12.0)
                    .color(color)
                    .width(Length::Fixed(14.0)),
                text(&step.title)
                    .size(12.0)
                    .color(if step.state == StepState::Running {
                        theme::TEXT
                    } else {
                        theme::MUTED
                    })
                    .width(Length::Fill)
                    .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
            ]
            .align_y(Alignment::Center),
        );
    }

    let mut body = column![
        text(format!("{} · {}", job.target.title, job.target.quant))
            .size(13.0)
            .color(theme::TEXT),
        steps,
    ]
    .spacing(12);

    if let Some(progress) = &job.progress {
        body = body.push(
            column![
                progress_bar(0.0..=100.0, progress.percent)
                    .girth(Length::Fixed(6.0))
                    .style(theme::bar(theme::ACCENT)),
                row![
                    text(&job.current)
                        .size(10.5)
                        .color(theme::SOFT)
                        .width(Length::Fill)
                        .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                    text(format!(
                        "{:.1} / {:.1} GB · {:.0}%",
                        progress.done_bytes as f32 / 1e9,
                        progress.total_bytes as f32 / 1e9,
                        progress.percent
                    ))
                    .size(10.5)
                    .font(crate::fonts::mono())
                    .color(theme::MUTED),
                ]
                .align_y(Alignment::Center)
                .spacing(8),
            ]
            .spacing(5),
        );
    } else if job.state == DownloadState::Running {
        // 引擎组件准备等步骤没有字节进度：跑马灯进度条持续单向滑动，避免看起来卡死。
        let elapsed = job.started.elapsed().as_millis() as f32;
        let phase = (elapsed % 1600.0) / 1600.0;
        body = body.push(
            column![
                canvas(chart::MarqueeBar {
                    phase,
                    color: theme::ACCENT,
                })
                .width(Length::Fill)
                .height(Length::Fixed(6.0)),
                text(&job.current)
                    .size(10.5)
                    .color(theme::SOFT)
                    .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
            ]
            .spacing(5),
        );
    }

    let status = match job.state {
        DownloadState::Running => Some((lang.download_running(), theme::MUTED)),
        DownloadState::Done => Some((lang.download_done(), theme::ACCENT)),
        DownloadState::Failed => Some((lang.download_failed(), theme::WARNING)),
        DownloadState::Stopped => Some((lang.download_stopped(), theme::WARNING)),
    };
    if let Some((status, color)) = status {
        body = body.push(text(status).size(11.5).color(color));
    }

    if !job.detail.trim().is_empty() {
        body = body.push(
            text(&job.detail)
                .size(10.5)
                .color(theme::SOFT)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
        );
    }

    if job.state == DownloadState::Running {
        body = body.push(
            row![
                Space::new().width(Length::Fill),
                components::danger_icon_maybe(
                    icons::STOP,
                    lang.action_stop_download(),
                    Some(Message::CancelDownload)
                ),
            ]
            .align_y(Alignment::Center),
        );
    } else {
        body = body.push(
            row![
                Space::new().width(Length::Fill),
                secondary(lang.action_close(), Message::CloseDialog),
            ]
            .align_y(Alignment::Center),
        );
    }

    dialog_card(
        lang.download_title(),
        Some(&job.title),
        lang.action_close(),
        body.into(),
    )
}

fn update_plan_dialog(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let mut rows: Vec<Element<'_, Message>> = Vec::new();

    if let Some(info) = &app.last_update_info {
        if let Some(control) = info.get("control") {
            rows.push(plan_row(
                "Runtime",
                control
                    .get("installed")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("—"),
                control
                    .get("offered")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("—"),
                &lang,
            ));
        }
        if let Some(engine) = info.get("engine") {
            rows.push(plan_row(
                "Engine",
                engine
                    .pointer("/installed/version")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("—"),
                engine
                    .pointer("/offered/version")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("—"),
                &lang,
            ));
        }
        if let Some(shapes) = info
            .get("shape_engines")
            .and_then(serde_json::Value::as_array)
        {
            for shape in shapes {
                let name = shape
                    .get("component")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("shape");
                rows.push(plan_row(
                    name,
                    shape
                        .get("installed")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("—"),
                    shape
                        .get("offered")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("—"),
                    &lang,
                ));
            }
        }
    }

    let mut body = column![
        text(lang.update_plan_title())
            .size(11.0)
            .font(crate::fonts::mono())
            .color(theme::SOFT)
    ]
    .spacing(10);

    if rows.is_empty() {
        body = body.push(
            text(lang.update_plan_empty())
                .size(12.0)
                .color(theme::MUTED),
        );
    } else {
        for row in rows {
            body = body.push(row);
        }
        body = body.push(text(lang.auto_update_hint()).size(11.0).color(theme::SOFT));
    }

    let install = if app.engine_update.is_some() && !app.engine_busy {
        components::primary(lang.update_plan_continue(), Message::InstallUpdate)
    } else {
        components::primary_maybe(lang.update_plan_continue(), None)
    };

    body = body.push(
        row![
            Space::new().width(Length::Fill),
            secondary(lang.action_close(), Message::CloseDialog),
            install,
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    );

    dialog_card(
        lang.update_plan_title(),
        Some(lang.updates_title()),
        lang.action_close(),
        body.into(),
    )
}

fn plan_row<'a>(
    name: &'a str,
    current: &'a str,
    offered: &'a str,
    lang: &crate::i18n::Lang,
) -> Element<'a, Message> {
    row![
        text(name.to_owned())
            .size(12.5)
            .font(crate::fonts::semibold())
            .color(theme::TEXT)
            .width(Length::Fixed(150.0)),
        text(format!("{} {}", lang.update_plan_current(), current))
            .size(11.5)
            .font(crate::fonts::mono())
            .color(theme::MUTED),
        text("→").size(12.0).color(theme::SOFT),
        text(format!("{} {}", lang.update_plan_offered(), offered))
            .size(11.5)
            .font(crate::fonts::mono())
            .color(if current == offered {
                theme::MUTED
            } else {
                theme::WARNING
            }),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .into()
}

fn task_overlay(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let mut list = column![].spacing(8).width(Length::Fixed(316.0));

    for task in app.tasks.iter().rev() {
        let mut card = column![
            row![
                text(&task.title)
                    .size(12.5)
                    .font(crate::fonts::semibold())
                    .color(theme::TEXT),
                Space::new().width(Length::Fill),
                components::status_badge(lang.task_running(), Tone::Warning),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            container(
                scrollable(
                    text(&task.detail)
                        .size(11.0)
                        .color(theme::MUTED)
                        .width(Length::Fill)
                        .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                )
                .style(theme::scroll),
            )
            .max_height(44),
        ]
        .spacing(5);

        if let Some(progress) = task.progress {
            if progress.total_bytes > 0 && !progress.verifying {
                card = card.push(
                    progress_bar(0.0..=100.0, progress.percent.clamp(0.0, 100.0))
                        .girth(Length::Fixed(5.0))
                        .style(theme::bar(theme::WARNING)),
                );
            }
            if let Some(detail) = progress_text(&lang, &progress) {
                card = card.push(
                    text(detail)
                        .size(10.0)
                        .font(crate::fonts::mono())
                        .color(theme::SOFT),
                );
            }
        } else if task.title == lang.task_start() {
            card = card.push(text(lang.task_start_hint()).size(10).color(theme::SOFT));
        }

        card = card.push(
            text(task_elapsed(task.started.elapsed()))
                .size(10)
                .font(crate::fonts::mono())
                .color(theme::SOFT),
        );

        list = list.push(opaque(
            container(card)
                .style(theme::task_card(theme::WARNING))
                .width(Length::Fill)
                .padding(Padding::from([10.0, 12.0])),
        ));
    }

    container(list)
        .width(Length::Fill)
        .align_x(Alignment::End)
        .padding(Padding::from([12.0, 24.0]))
        .into()
}

fn progress_text(lang: &crate::i18n::Lang, progress: &TaskProgress) -> Option<String> {
    if progress.verifying {
        return Some(lang.task_verifying().to_owned());
    }
    let mut parts = Vec::new();
    if progress.total_bytes > 0 {
        parts.push(format!("{:.0}%", progress.percent.clamp(0.0, 100.0)));
    } else if progress.done_bytes > 0 {
        parts.push(format!(
            "{:.1} MB",
            progress.done_bytes as f64 / 1_000_000.0
        ));
    }
    if progress.speed_bps >= 1_000_000 {
        parts.push(format!(
            "{:.1} MB/s",
            progress.speed_bps as f64 / 1_000_000.0
        ));
    } else if progress.speed_bps > 0 {
        parts.push(format!("{:.0} KB/s", progress.speed_bps as f64 / 1_000.0));
    }
    if let Some(eta) = progress
        .eta_s
        .filter(|eta| progress.total_bytes > 0 && *eta > 0)
    {
        parts.push(if eta >= 60 {
            format!("{} {} min", lang.task_remaining(), eta / 60)
        } else {
            format!("{} {} s", lang.task_remaining(), eta)
        });
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

fn task_elapsed(elapsed: std::time::Duration) -> String {
    let secs = elapsed.as_secs();
    if secs >= 60 {
        format!("{}m {:02}s", secs / 60, secs % 60)
    } else {
        format!("{secs}s")
    }
}

fn toast_layer(message: &str) -> Element<'_, Message> {
    container(
        container(
            row![
                components::dot(theme::ACCENT),
                text(message).size(12.5).color(theme::TEXT),
            ]
            .spacing(9)
            .align_y(Alignment::Center),
        )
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
