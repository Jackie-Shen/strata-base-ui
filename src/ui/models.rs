//! 模型库：左列配置、右侧所选配置编辑器；运行开关与配置操作分组。

use iced::widget::{Space, button, column, container, pick_list, row, text, text_input};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Dialog, Message};
use crate::i18n::Lang;
use crate::model::*;
use crate::theme;
use crate::ui::components::{self, badge, divider, dot, primary_maybe, secondary, small};

const QUANT_OPTIONS: [&str; 4] = ["Q4", "Q5", "Q8", "F16"];

pub fn view(app: &App) -> Element<'_, Message> {
    let mut body = column![page_head(app)].spacing(12);
    if app.phase.is_ready() {
        body = body.push(runtime_strip(app));
    }
    body = body.push(
        row![profile_list(app), profile_editor(app)]
            .spacing(12)
            .align_y(Alignment::Start),
    );

    body.width(Length::Fill).into()
}

fn page_head(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    row![
        column![
            text(lang.models_eyebrow())
                .size(9.5)
                .font(crate::fonts::mono())
                .color(theme::SOFT),
            text(lang.models_title())
                .size(27.0)
                .font(crate::fonts::semibold())
                .color(theme::TEXT),
            text(lang.models_desc())
                .size(11.5)
                .color(theme::MUTED)
                .width(Length::Fill),
        ]
        .spacing(2),
        crate::ui::locale_toggle(app),
    ]
    .align_y(Alignment::Start)
    .padding(Padding {
        top: 0.0,
        right: 0.0,
        bottom: 2.0,
        left: 0.0,
    })
    .into()
}

fn runtime_strip(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let profile = app
        .running_profile()
        .or_else(|| Some(app.selected_profile()))
        .expect("profile");

    let state = row![
        dot(theme::ACCENT),
        text(lang.current_running())
            .size(10.0)
            .font(crate::fonts::mono())
            .color(theme::SOFT),
        text(&profile.name)
            .size(13.0)
            .font(crate::fonts::semibold())
            .color(theme::TEXT),
        if app.phase == ServicePhase::Ready {
            components::badge(lang.serving(), Tone::Success)
        } else {
            components::badge(lang.service_unready(), Tone::Warning)
        },
        text(format!(
            "{} · {} · {}",
            profile.model,
            app.client_base_url()
                .unwrap_or_else(|| profile.client_url()),
            match profile.scope {
                Scope::Local => lang.label_local_only(),
                Scope::Lan => lang.label_lan(),
            }
        ))
        .size(11.5)
        .color(theme::MUTED),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    container(
        row![
            state,
            Space::new().width(Length::Fill),
            small(lang.action_connect(), Message::OpenDialog(Dialog::Connect)),
            components::small_maybe(
                lang.action_unload(),
                (app.phase == ServicePhase::Ready).then_some(Message::UnloadModel)
            ),
            small(lang.action_restart(), Message::RestartService),
        ]
        .spacing(7)
        .align_y(Alignment::Center),
    )
    .style(theme::accent_panel)
    .padding(Padding::from([9.0, 15.0]))
    .width(Length::Fill)
    .into()
}

fn profile_list(app: &App) -> Element<'_, Message> {
    let lang = app.lang();

    let mut items = column![].spacing(6);
    for (index, profile) in app.profiles.iter().enumerate() {
        items = items.push(profile_item(app, index, profile));
    }

    let head = row![
        text(lang.configs())
            .size(11.0)
            .font(crate::fonts::mono())
            .color(theme::SOFT),
        Space::new().width(Length::Fill),
        small(lang.import_gguf(), Message::OpenDialog(Dialog::ImportGguf)),
        small(lang.new_profile(), Message::NewProfile),
    ]
    .spacing(5)
    .align_y(Alignment::Center);

    container(column![head, items].spacing(10))
        .style(theme::panel)
        .padding(14)
        .width(Length::Fixed(292.0))
        .into()
}

fn profile_item<'a>(app: &App, index: usize, profile: &'a Profile) -> Element<'a, Message> {
    let lang = app.lang();
    let selected = app.selected == index;
    let running = app.service_profile == Some(index) && app.phase.is_ready();

    let mut top = row![
        text(&profile.name)
            .size(13.0)
            .font(crate::fonts::semibold())
            .color(theme::TEXT)
    ]
    .spacing(5)
    .align_y(Alignment::Center);

    if running {
        top = top.push(badge(lang.label_running(), Tone::Success));
    } else if profile.dirty {
        top = top.push(badge(lang.label_dirty(), Tone::Warning));
    }

    let host = match profile.scope {
        Scope::Local => "127.0.0.1",
        Scope::Lan => "0.0.0.0",
    };

    button(
        column![
            top,
            text(format!("{} · {}", profile.model, profile.quant))
                .size(11.5)
                .color(iced::Color::from_rgb8(0xA9, 0xB8, 0xC0)),
            text(format!(
                "{}:{} · {}",
                host,
                profile.port,
                profile.context_label()
            ))
            .size(10.5)
            .color(theme::SOFT),
        ]
        .spacing(2),
    )
    .width(Length::Fill)
    .padding(Padding::from([8.0, 10.0]))
    .style(theme::profile_item(selected))
    .on_press(Message::SelectProfile(index))
    .into()
}

fn profile_editor(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let profile = app.selected_profile();
    let running = app.service_profile == Some(app.selected) && app.phase.is_ready();

    let title_badges: Element<'_, Message> = {
        let mut badges = row![].spacing(5);
        if running {
            badges = badges.push(badge(lang.label_running(), Tone::Success));
        }
        if profile.dirty {
            badges = badges.push(badge(lang.label_dirty(), Tone::Warning));
        }
        badges.into()
    };

    let host = match profile.scope {
        Scope::Local => "127.0.0.1",
        Scope::Lan => "0.0.0.0",
    };

    let action_label = if running {
        lang.action_pause()
    } else {
        lang.action_start()
    };
    let action_message = if app.phase == ServicePhase::External
        || matches!(app.phase, ServicePhase::Starting | ServicePhase::Stopping)
        || profile.source_config.is_none()
        || profile.missing
    {
        None
    } else {
        Some(Message::ToggleSelected)
    };
    let action_style_is_pause = running;

    let editor_actions = row![
        components::danger(lang.remove_profile(), Message::RequestRemoveProfile),
        container(Space::new())
            .width(Length::Fixed(1.0))
            .height(Length::Fixed(24.0))
            .style(|_| container::Style {
                background: Some(iced::Background::Color(theme::BORDER)),
                ..container::Style::default()
            }),
        secondary(lang.action_save(), Message::SaveProfile),
        if action_style_is_pause {
            components::danger(action_label, Message::ToggleSelected)
        } else {
            primary_maybe(action_label, action_message)
        },
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let header = row![
        column![
            text(lang.profile_editor())
                .size(9.5)
                .font(crate::fonts::mono())
                .color(theme::SOFT),
            row![
                text(&profile.name)
                    .size(22.0)
                    .font(crate::fonts::semibold())
                    .color(theme::TEXT),
                title_badges,
            ]
            .spacing(7)
            .align_y(Alignment::Center),
            text(format!(
                "{} · {} · {} · {}:{}",
                profile.model,
                profile.quant,
                profile.context_label(),
                host,
                profile.port
            ))
            .size(11.0)
            .color(theme::SOFT),
        ]
        .spacing(2),
        Space::new().width(Length::Fill),
        editor_actions,
    ]
    .align_y(Alignment::Start)
    .padding(Padding {
        top: 0.0,
        right: 0.0,
        bottom: 13.0,
        left: 0.0,
    });

    let content = column![
        header,
        divider(),
        model_section(app),
        divider(),
        runtime_section(app),
        divider(),
        service_section(app),
        divider(),
        args_section(app),
        divider(),
        row![
            text(lang.save_note())
                .size(11.0)
                .color(theme::SOFT)
                .width(Length::Fill),
        ],
    ]
    .spacing(12);

    container(content)
        .style(theme::panel)
        .padding(Padding::from([15.0, 18.0]))
        .width(Length::Fill)
        .into()
}

fn section(label: impl Into<String>) -> Element<'static, Message> {
    text(label.into())
        .size(11.0)
        .font(crate::fonts::mono())
        .color(iced::Color::from_rgb8(0x9F, 0xB4, 0xA8))
        .into()
}

fn model_section(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let profile = app.selected_profile();

    let mut model_options: Vec<String> = app
        .available_models
        .iter()
        .map(|model| model.name.clone())
        .collect();
    model_options.sort();
    model_options.dedup();
    if !profile.model.is_empty() && !model_options.contains(&profile.model) {
        model_options.push(profile.model.clone());
    }
    if model_options.is_empty() {
        model_options.push("未发现已安装模型".to_owned());
    }

    let model_field = components::field(
        lang.model(),
        pick_list(
            model_options,
            Some(profile.model.clone()),
            Message::EditorModel,
        )
        .text_size(12.5)
        .padding([6, 8])
        .width(Length::Fill)
        .style(theme::pick),
    );

    let quant_control: Element<'_, Message> = if profile.source_config.is_some() {
        container(
            text(profile.quant.clone())
                .size(12.5)
                .color(theme::MUTED)
                .width(Length::Fill),
        )
        .style(theme::readout)
        .padding(iced::Padding::from([7.0, 9.0]))
        .width(Length::Fill)
        .into()
    } else {
        pick_list(
            QUANT_OPTIONS
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>(),
            Some(profile.quant.clone()),
            Message::EditorQuant,
        )
        .text_size(12.5)
        .padding([6, 8])
        .width(Length::Fill)
        .style(theme::pick)
        .into()
    };
    let quant_field = components::field(lang.quant(), quant_control);

    let mut content = column![
        section(lang.section_model()),
        row![model_field, quant_field].spacing(10),
    ]
    .spacing(8);

    if profile.source_config.is_none() || profile.missing {
        content = content.push(
            container(
                row![
                    text(if profile.source_config.is_none() {
                        match profile.local_path.as_deref() {
                            Some(path) => {
                                let name = std::path::Path::new(path)
                                    .file_name()
                                    .and_then(|name| name.to_str())
                                    .unwrap_or(path);
                                if profile.missing {
                                    format!("已登记的本地 GGUF 缺失：{name}；请重新定位。")
                                } else {
                                    format!("已登记本地 GGUF：{name}；尚未绑定运行配置。")
                                }
                            }
                            None => "尚未绑定模型运行配置；保存后仍需在模型库选择已安装模型。"
                                .to_owned(),
                        }
                    } else {
                        lang.missing_file().to_owned()
                    })
                    .size(11.5)
                    .color(theme::WARNING),
                    Space::new().width(Length::Fill),
                    if profile.source_config.is_none() {
                        small(lang.relocate(), Message::RelocateModel)
                    } else {
                        Space::new().width(Length::Fixed(0.0)).into()
                    },
                ]
                .align_y(Alignment::Center),
            )
            .style(|_| container::Style {
                background: Some(iced::Background::Color(iced::Color::from_rgb8(
                    0x2A, 0x23, 0x18,
                ))),
                border: iced::Border {
                    color: iced::Color::from_rgb8(0x65, 0x52, 0x3A),
                    width: 1.0,
                    radius: 6.0.into(),
                },
                ..container::Style::default()
            })
            .padding(Padding::from([5.0, 8.0]))
            .width(Length::Fill),
        );
    }

    content.into()
}

fn runtime_section(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let profile = app.selected_profile();

    let context_label = profile.context_label();
    let mut context_options: Vec<String> = [8u32, 16, 32, 64, 128, 200, 256, 512]
        .iter()
        .map(|value| format!("{value}K"))
        .collect();
    if !context_options.contains(&context_label) {
        context_options.push(context_label.clone());
        context_options.sort_by_key(|value| context_from_label(value));
    }
    let context = components::field(
        lang.context_length(),
        pick_list(context_options, Some(context_label), move |value| {
            Message::EditorContext(context_from_label(&value))
        })
        .text_size(12.5)
        .padding([6, 8])
        .width(Length::Fill)
        .style(theme::pick),
    );

    let parallel = components::field(
        lang.parallel(),
        text_input("4", &profile.parallel)
            .on_input(Message::EditorParallel)
            .padding(7)
            .size(12.5)
            .style(theme::input),
    );

    let alias = components::field(
        lang.alias(),
        text_input("qwen3-8b, fast", &profile.aliases)
            .on_input(Message::EditorAliases)
            .padding(7)
            .size(12.5)
            .style(theme::input),
    );

    let drafting = components::field(
        lang.drafting(),
        pick_list(
            vec![
                lang.drafting_auto(),
                lang.drafting_mtp(),
                lang.drafting_dflash(),
                lang.drafting_off(),
            ],
            Some(drafting_label(&lang, profile.drafting)),
            move |value| {
                Message::EditorDrafting(drafting_from_label(&Lang::new(app.locale), &value))
            },
        )
        .text_size(12.5)
        .padding([6, 8])
        .width(Length::Fill)
        .style(theme::pick),
    );

    column![
        section(lang.section_runtime()),
        row![context, parallel].spacing(10),
        alias,
        text(lang.alias_hint()).size(10.5).color(theme::SOFT),
        row![drafting].width(Length::Fill),
    ]
    .spacing(8)
    .into()
}

fn service_section(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let profile = app.selected_profile();

    let local_label = lang.label_local_only();
    let lan_label = lang.label_lan();
    let scope = components::field(
        lang.scope(),
        pick_list(
            vec![local_label, lan_label],
            Some(match profile.scope {
                Scope::Local => local_label,
                Scope::Lan => lan_label,
            }),
            move |value| {
                if value == lan_label {
                    Message::EditorScope(Scope::Lan)
                } else {
                    Message::EditorScope(Scope::Local)
                }
            },
        )
        .text_size(12.5)
        .padding([6, 8])
        .width(Length::Fill)
        .style(theme::pick),
    );

    let port = components::field(
        lang.port(),
        text_input("8080", &profile.port)
            .on_input(Message::EditorPort)
            .padding(7)
            .size(12.5)
            .font(crate::fonts::mono())
            .style(theme::input),
    );

    let token = components::field(
        lang.api_token(),
        text_input("sk-…", &profile.api_key)
            .on_input(Message::EditorApiKey)
            .secure(true)
            .padding(7)
            .size(12.5)
            .font(crate::fonts::mono())
            .style(theme::input),
    );

    column![
        section(lang.section_service()),
        row![scope, port, token].spacing(10),
        text(lang.token_hint()).size(10.5).color(theme::SOFT),
    ]
    .spacing(8)
    .into()
}

fn args_section(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let profile = app.selected_profile();

    let head = row![
        section(lang.extra_args()),
        Space::new().width(Length::Fill),
        small("+", Message::AddArg),
    ]
    .align_y(Alignment::Center);

    let mut list = column![].spacing(6);
    if profile.user_args.is_empty() {
        list = list.push(text(lang.no_extra_args()).size(11.0).color(theme::SOFT));
    } else {
        for (index, arg) in profile.user_args.iter().enumerate() {
            list = list.push(
                row![
                    text_input("--flag", &arg.key)
                        .on_input(move |value| Message::ArgKey(index, value))
                        .padding(5)
                        .size(11.5)
                        .font(crate::fonts::mono())
                        .style(theme::input)
                        .width(Length::FillPortion(1)),
                    text_input("value", &arg.value)
                        .on_input(move |value| Message::ArgValue(index, value))
                        .padding(5)
                        .size(11.5)
                        .font(crate::fonts::mono())
                        .style(theme::input)
                        .width(Length::FillPortion(1)),
                    button(text("×").size(15.0).color(theme::DANGER))
                        .padding(Padding::from([4.0, 9.0]))
                        .style(theme::secondary())
                        .on_press(Message::RequestRemoveArg(index)),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            );
        }
    }

    column![
        head,
        list,
        text(lang.extra_hint()).size(10.5).color(theme::SOFT),
    ]
    .spacing(8)
    .into()
}

fn context_from_label(label: &str) -> u32 {
    let trimmed = label.trim();
    let (number, multiplier) = if let Some(value) = trimmed
        .strip_suffix('M')
        .or_else(|| trimmed.strip_suffix('m'))
    {
        (value, 1024)
    } else if let Some(value) = trimmed
        .strip_suffix('K')
        .or_else(|| trimmed.strip_suffix('k'))
    {
        (value, 1)
    } else {
        (trimmed, 1)
    };
    number
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|value| *value > 0)
        .map(|value| value.saturating_mul(multiplier))
        .unwrap_or(32)
}

fn drafting_label(lang: &Lang, drafting: Drafting) -> &'static str {
    match drafting {
        Drafting::Auto => lang.drafting_auto(),
        Drafting::Mtp => lang.drafting_mtp(),
        Drafting::DFlash => lang.drafting_dflash(),
        Drafting::Off => lang.drafting_off(),
    }
}

fn drafting_from_label(lang: &Lang, label: &str) -> Drafting {
    if label == lang.drafting_auto() {
        Drafting::Auto
    } else if label == lang.drafting_mtp() {
        Drafting::Mtp
    } else if label == lang.drafting_dflash() {
        Drafting::DFlash
    } else {
        Drafting::Off
    }
}
