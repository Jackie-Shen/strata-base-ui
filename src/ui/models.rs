//! 模型库：左列配置、右侧所选配置编辑器；运行开关与配置操作分组。

use std::collections::{HashMap, HashSet};

use iced::widget::{
    Space, button, checkbox, column, container, keyed_column, pick_list, row, scrollable, text,
    text_input,
};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Message};
use crate::i18n::Lang;
use crate::model::*;
use crate::service;
use crate::theme;
use crate::ui::components::{self, badge, divider, primary_icon_maybe, secondary, small};
use crate::{icons, ui::components::danger_icon_maybe};

pub fn view(app: &App) -> Element<'_, Message> {
    let compact = app.settings.window_width < 1080.0;
    let list = profile_list(app, compact);
    let editor =
        keyed_column![(app.selected_profile().id, profile_editor(app))].width(Length::Fill);
    let layout: Element<'_, Message> = if compact {
        column![list, editor].spacing(14).into()
    } else {
        row![list, editor]
            .spacing(14)
            .align_y(Alignment::Start)
            .into()
    };
    column![runtime_strip(app), layout]
        .spacing(14)
        .width(Length::Fill)
        .into()
}

fn runtime_strip(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let active = matches!(
        app.phase,
        ServicePhase::Starting
            | ServicePhase::Ready
            | ServicePhase::Unready
            | ServicePhase::Stopping
    );
    let profile = app.runtime_profile();

    let state = if let Some(profile) = profile.filter(|_| active) {
        column![
            row![
                components::status_dot(app.phase.tone()),
                text(lang.current_running()).size(11).color(theme::MUTED),
                badge(super::phase_label(&lang, app.phase), app.phase.tone()),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            text(&profile.name)
                .size(14.0)
                .font(crate::fonts::semibold())
                .color(theme::TEXT)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
            text(format!(
                "{} · {} · {}",
                profile.model,
                profile.quant,
                match profile.scope {
                    Scope::Local => lang.label_local_only(),
                    Scope::Lan => lang.label_lan(),
                }
            ))
            .size(11.5)
            .color(theme::MUTED)
            .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
        ]
        .spacing(5)
    } else {
        column![
            text(match app.phase {
                ServicePhase::External => lang.service_external(),
                ServicePhase::Unknown => lang.service_unknown(),
                _ => lang.no_instance(),
            })
            .size(13.0)
            .font(crate::fonts::semibold())
            .color(theme::TEXT),
            text(match app.phase {
                ServicePhase::External => lang.service_external_hint(),
                ServicePhase::Unknown => lang.service_unknown_hint(),
                _ => lang.no_instance_hint(),
            })
            .size(11.5)
            .color(theme::MUTED),
        ]
        .spacing(4)
    };

    let mut content = row![state.width(Length::Fill)]
        .spacing(8)
        .align_y(Alignment::Center);

    if profile.is_some() && app.phase.is_ready() {
        content = content
            .push(components::small_icon(
                icons::STOP,
                lang.action_unload(),
                Message::UnloadModel,
            ))
            .push(components::small_icon(
                icons::RESTART,
                lang.action_restart(),
                Message::RestartService,
            ));
    }

    container(content)
        .style(if active {
            theme::accent_panel
        } else {
            theme::neutral_panel
        })
        .padding(Padding::from([10.0, 16.0]))
        .width(Length::Fill)
        .into()
}

fn profile_list(app: &App, compact: bool) -> Element<'_, Message> {
    let lang = app.lang();

    let mut items = column![].spacing(6);
    for (index, profile) in app.profiles.iter().enumerate() {
        items = items.push(profile_item(app, index, profile));
    }

    let head = row![
        text(lang.configs())
            .size(13)
            .font(crate::fonts::semibold())
            .color(theme::TEXT),
        Space::new().width(Length::Fill),
        components::small_icon(icons::PLUS, lang.new_profile(), Message::NewProfile),
    ]
    .spacing(5)
    .align_y(Alignment::Center);

    container(
        column![
            head,
            divider(),
            container(scrollable(items).style(theme::scroll).width(Length::Fill)).max_height(
                if compact {
                    152
                } else if app.settings.window_height < 700.0 {
                    250
                } else {
                    380
                }
            ),
        ]
        .spacing(10),
    )
    .style(theme::panel)
    .padding(14)
    .width(if compact {
        Length::Fill
    } else if app.settings.window_width < 1140.0 {
        Length::Fixed(196.0)
    } else {
        Length::Fixed(232.0)
    })
    .into()
}

fn profile_item<'a>(app: &App, index: usize, profile: &'a Profile) -> Element<'a, Message> {
    let lang = app.lang();
    let selected = app.selected == index;
    let running = app.service_profile == Some(index) && app.phase.is_ready();

    let status = if running {
        badge(lang.label_running(), Tone::Success)
    } else if profile.missing {
        badge(lang.label_missing_model(), Tone::Warning)
    } else if profile.dirty {
        badge(lang.label_dirty(), Tone::Warning)
    } else {
        badge(lang.label_ready(), Tone::Neutral)
    };
    let mut badges = row![status].spacing(5);
    if profile.custom {
        badges = badges.push(badge(lang.label_custom(), Tone::Accent));
    }
    if app.settings.default_profile_id == Some(profile.id) {
        badges = badges.push(badge(lang.default_profile(), Tone::Neutral));
    }

    let indicator = container(Space::new())
        .width(Length::Fixed(3.0))
        .height(Length::Fixed(18.0))
        .style(move |_| container::Style {
            background: Some(iced::Background::Color(if selected {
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

    button(
        container(
            row![
                indicator,
                column![
                    text(&profile.name)
                        .size(13)
                        .font(crate::fonts::semibold())
                        .color(theme::TEXT)
                        .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                    text(format!("{} · {}", profile.model, profile.quant))
                        .size(11.5)
                        .color(theme::MUTED)
                        .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                    text(format!(
                        "{} · {} {} · {}:{}",
                        profile.context_label(),
                        lang.parallel_short(),
                        profile.parallel,
                        if profile.scope == Scope::Local {
                            lang.label_local_only()
                        } else {
                            lang.label_lan()
                        },
                        profile.port
                    ))
                    .size(10.5)
                    .color(theme::SOFT),
                    badges,
                ]
                .spacing(4)
                .width(Length::Fill),
            ]
            .spacing(9)
            .align_y(Alignment::Center),
        )
        .padding(Padding::from([9.0, 11.0])),
    )
    .padding(0)
    .width(Length::Fill)
    .style(theme::profile_item(selected))
    .on_press(Message::SelectProfile(index))
    .into()
}

fn profile_editor(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let profile = app.selected_profile();
    let running = app.service_profile == Some(app.selected) && app.phase.is_ready();

    let draft_pending = app.draft_check_pending();
    let can_start = (app.phase.can_start() || app.phase.is_ready())
        && app.cli.is_some()
        && app.selected_ready_to_start()
        && !draft_pending;
    let can_download =
        app.cli.is_some() && (app.download_target().is_some() || app.draft_download_required());
    let action_label = if running {
        lang.action_pause()
    } else if can_start {
        lang.action_start()
    } else if can_download {
        lang.action_download()
    } else if draft_pending {
        lang.draft_checking()
    } else {
        lang.action_start()
    };
    let action_message = if running || can_start {
        Some(Message::ToggleSelected)
    } else if can_download {
        Some(Message::BeginDownload)
    } else {
        None
    };

    let remove_message = (!running
        && app.profiles.len() > 1
        && !matches!(app.phase, ServicePhase::Starting | ServicePhase::Stopping)
        && app.pending_start != Some(app.selected))
    .then_some(Message::RequestRemoveProfile);

    let action_icon = if running {
        icons::STOP
    } else if can_start {
        icons::PLAY
    } else if can_download {
        icons::DOWNLOAD
    } else {
        icons::PLAY
    };

    let editor_actions = row![
        danger_icon_maybe(icons::TRASH, lang.delete_profile(), remove_message),
        components::secondary_maybe(
            lang.default_profile(),
            (!profile.cli_profile.is_empty()
                && app.settings.default_profile_id != Some(profile.id))
            .then_some(Message::SetDefaultProfile),
        ),
        secondary(lang.action_save(), Message::SaveProfile),
        container(Space::new())
            .width(Length::Fixed(1.0))
            .height(Length::Fixed(24.0))
            .style(|_| container::Style {
                background: Some(iced::Background::Color(theme::BORDER)),
                ..container::Style::default()
            }),
        if running {
            danger_icon_maybe(action_icon, action_label, action_message)
        } else {
            primary_icon_maybe(action_icon, action_label, action_message)
        },
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let mut title = row![
        theme::h3(lang.profile_editor()),
        badge(
            if profile.dirty {
                lang.label_dirty()
            } else {
                lang.label_saved()
            },
            if profile.dirty {
                Tone::Warning
            } else {
                Tone::Neutral
            },
        ),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    if profile.custom {
        title = title.push(badge(lang.label_custom(), Tone::Accent));
    }
    title = title.width(Length::Fill);

    let header = column![
        row![title, editor_actions]
            .spacing(8)
            .align_y(Alignment::Center),
        components::field(
            lang.profile_name(),
            text_input(lang.profile_name(), &profile.name)
                .on_input(Message::EditorName)
                .padding(7)
                .size(13)
                .style(theme::input),
        ),
    ]
    .spacing(12);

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
            text(if running && profile.dirty {
                lang.running_edit_note()
            } else if app.cli.is_none() {
                lang.runtime_required()
            } else {
                lang.save_note()
            })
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

#[derive(Default)]
pub(crate) struct ModelOptions {
    models: Vec<ModelChoice>,
    quants: HashMap<String, Vec<ModelChoice>>,
}

impl ModelOptions {
    pub(crate) fn build(
        catalog: &[CatalogFamily],
        installed: &[DiscoveredModel],
        lang: &Lang,
    ) -> Self {
        let mut options = Self::default();
        let downloaded = lang.label_downloaded();
        let mut ids = HashSet::new();
        let mut catalog_titles = HashSet::new();
        for family in catalog {
            let mut choice = ModelChoice::new(family.family.clone(), family.title.clone());
            if family.sizes.iter().any(|size| size.installed) {
                choice = choice.with_note(downloaded);
            } else if family.sizes.iter().any(|size| size.third_party.is_some()) {
                choice = choice.with_note(lang.label_third_party());
            }
            options.models.push(choice);

            if !family.sizes.is_empty() && catalog_titles.insert(family.title.as_str()) {
                let quants = options.quants.entry(family.title.clone()).or_default();
                for size in &family.sizes {
                    let mut quant = ModelChoice::new(size.id.clone(), size.label.clone());
                    if size.installed {
                        quant = quant.with_note(downloaded);
                    } else if size.third_party.is_some() {
                        quant = quant.with_note(lang.label_third_party());
                    }
                    quants.push(quant);
                }
            }
            ids.extend(family.sizes.iter().map(|size| size.id.to_ascii_lowercase()));
        }

        let installed: Vec<_> = installed
            .iter()
            .map(|model| (model, service::model_display_name(&model.name)))
            .collect();
        let mut counts = HashMap::new();
        for (_, label) in &installed {
            *counts.entry(label.as_str()).or_insert(0usize) += 1;
        }
        for (model, label) in &installed {
            let quant = service::quant_for_name(&model.name);
            let note = if model.custom {
                lang.label_custom().to_owned()
            } else {
                downloaded.to_owned()
            };
            let mark = |choice: ModelChoice| {
                if model.custom {
                    choice.with_custom()
                } else {
                    choice
                }
            };
            if !catalog_titles.contains(label.as_str()) {
                options.quants.entry(label.clone()).or_default().push(mark(
                    ModelChoice::new(model.id.clone(), quant.clone()).with_note(note.clone()),
                ));
            }
            if !ids.contains(&model.id.to_ascii_lowercase()) {
                let label = if catalog.is_empty() && counts[label.as_str()] > 1 {
                    format!("{label} · {quant}")
                } else {
                    label.clone()
                };
                options.models.push(mark(
                    ModelChoice::new(model.id.clone(), label).with_note(note),
                ));
            }
        }

        for choices in std::iter::once(&mut options.models).chain(options.quants.values_mut()) {
            choices.sort_by(|a, b| {
                a.custom
                    .cmp(&b.custom)
                    .then_with(|| a.label.cmp(&b.label))
                    .then_with(|| a.id.cmp(&b.id))
            });
            choices.dedup();
        }
        options
    }
}

fn model_section(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let profile = app.selected_profile();
    let choices = app.model_options.models.as_slice();
    let selected = choices
        .iter()
        .find(|choice| choice.id.eq_ignore_ascii_case(&profile.model_id))
        .or_else(|| choices.iter().find(|choice| choice.label == profile.model))
        .cloned()
        .or_else(|| {
            (!profile.model.is_empty())
                .then(|| ModelChoice::new(profile.model_id.clone(), profile.model.clone()))
        });
    let model_field = components::field(
        lang.model(),
        pick_list(choices, selected, Message::EditorModel)
            .placeholder(lang.no_installed_models())
            .text_size(12.5)
            .padding([6, 8])
            .width(Length::Fill)
            .style(theme::pick)
            .menu_style(theme::pick_menu),
    );

    let quant_choices = app
        .model_options
        .quants
        .get(&profile.model)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let quant_selected = quant_choices
        .iter()
        .find(|choice| choice.id.eq_ignore_ascii_case(&profile.model_id))
        .or_else(|| {
            quant_choices
                .iter()
                .find(|choice| choice.label == profile.quant)
        })
        .cloned()
        .or_else(|| {
            (!profile.quant.is_empty())
                .then(|| ModelChoice::new(profile.model_id.clone(), profile.quant.clone()))
        });
    let quant_field = components::field(
        lang.quant(),
        pick_list(quant_choices, quant_selected, Message::EditorQuant)
            .placeholder(lang.no_data())
            .text_size(12.5)
            .padding([6, 8])
            .width(Length::Fill)
            .style(theme::pick)
            .menu_style(theme::pick_menu),
    );

    let mut content = column![
        components::section_title(lang.section_model()),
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
                                    lang.local_gguf_missing().replace("{file}", name)
                                } else {
                                    lang.local_gguf_unbound().replace("{file}", name)
                                }
                            }
                            None => {
                                if app.download_target().is_some() {
                                    lang.download_needed().to_owned()
                                } else if app.selected_catalog_size().is_some() {
                                    lang.bind_installed_model().to_owned()
                                } else {
                                    lang.download_unavailable().to_owned()
                                }
                            }
                        }
                    } else {
                        lang.missing_file().to_owned()
                    })
                    .size(11.5)
                    .color(theme::WARNING)
                    .width(Length::Fill),
                    if profile.source_config.is_none() && profile.local_path.is_some() {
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

    // 模型/量化下拉的数据源为空时，点开只会得到一个空列表；直接说明原因。
    if app.cli.is_none() || (app.catalog.is_empty() && app.available_models.is_empty()) {
        content = content.push(
            text(lang.catalog_unavailable())
                .size(11.0)
                .color(theme::WARNING)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
        );
    }

    // 自有构建：说明它按哪个官方家族/规格运行，避免被误认为官方可下载型号。
    if profile.custom {
        let base = if profile.custom_base.trim().is_empty() {
            lang.label_custom().to_owned()
        } else {
            profile.custom_base.clone()
        };
        content = content.push(
            text(lang.custom_model_hint().replace("{base}", &base))
                .size(11.0)
                .color(theme::ACCENT)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
        );
    } else if let Some(size) = app.selected_catalog_size()
        && size.third_party.is_some()
        && !size.installed
    {
        let base = service::custom_base_label(&size.family, &size.model);
        content = content.push(
            text(lang.third_party_hint().replace("{base}", &base))
                .size(11.0)
                .color(theme::ACCENT)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
        );
    }

    let catalog_size = app.selected_catalog_size();
    let images_supported = catalog_size.map(|size| size.images).unwrap_or(true);
    // Hy4-Flash、Inkling-2-Mini、Ling-3.2-Air 的图片编码是随模型下发的 `.strata`
    // 视觉分片，由引擎自行调度，没有 mmproj 那种 GPU/CPU 设备选项。
    let device_optional = !catalog_size.is_some_and(|size| {
        matches!(
            size.family.as_str(),
            "hy4-flash" | "inkling-2-mini" | "ling-3.2-air"
        )
    });
    let mut image_controls = column![
        checkbox(profile.images && images_supported)
            .label(lang.images())
            .on_toggle_maybe(images_supported.then_some(Message::EditorImages))
            .size(15.0)
            .text_size(13)
            .style(theme::checkbox_style),
        text(if images_supported {
            lang.images_hint()
        } else {
            lang.images_unsupported()
        })
        .size(11.5)
        .color(theme::MUTED)
        .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
    ]
    .spacing(8);
    if images_supported && device_optional {
        let gpu_label = lang.vision_gpu();
        let selected = if profile.vision_gpu {
            gpu_label
        } else {
            lang.vision_cpu()
        };
        image_controls = image_controls.push(
            row![
                text(lang.vision_device()).size(12).color(theme::LABEL),
                pick_list(
                    [gpu_label, lang.vision_cpu()],
                    Some(selected),
                    move |value| Message::EditorVisionGpu(value == gpu_label),
                )
                .text_size(12.5)
                .padding([6, 8])
                .width(Length::Fixed(100.0))
                .style(theme::pick)
                .menu_style(theme::pick_menu),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        );
    }
    content = content.push(
        container(image_controls)
            .padding([12, 14])
            .width(Length::Fill)
            .style(theme::readout),
    );

    content.into()
}

fn runtime_section(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let profile = app.selected_profile();

    let context_label = profile.context_label();
    let mut context_options: Vec<String> =
        context_options_for(app.selected_catalog_size().map(|size| size.family.as_str()))
            .into_iter()
            .map(|tokens| format_context(tokens / 1024))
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
        .style(theme::pick)
        .menu_style(theme::pick_menu),
    );

    let parallel = components::field(
        lang.parallel(),
        text_input("1", &profile.parallel)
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

    let mut drafting_choices = Vec::new();
    // Auto 可能选中任意一种；只有两种都可用时才提供，避免选到已在 config/drafters.json 关闭的方式。
    if app.mtp_available() && app.dflash_available() {
        drafting_choices.push(lang.drafting_auto());
    }
    if app.mtp_available() {
        drafting_choices.push(lang.drafting_mtp());
    }
    if app.dflash_available() {
        drafting_choices.push(lang.drafting_dflash());
    }
    drafting_choices.push(lang.drafting_off());

    let drafting = components::field(
        lang.drafting(),
        pick_list(
            drafting_choices,
            Some(drafting_label_for(app, &lang, profile.drafting)),
            move |value| {
                Message::EditorDrafting(drafting_from_label(&Lang::new(app.locale), &value))
            },
        )
        .text_size(12.5)
        .padding([6, 8])
        .width(Length::Fill)
        .style(theme::pick)
        .menu_style(theme::pick_menu),
    );

    let mut section = column![
        components::section_title(lang.section_runtime()),
        row![context, parallel].spacing(10),
        row![alias, drafting].spacing(10),
    ]
    .spacing(8);
    if !app.mtp_available() {
        section = section.push(
            text(lang.third_party_no_mtp())
                .size(10.5)
                .color(theme::SOFT)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
        );
    }
    if let Some(status) = draft_status(app) {
        section = section.push(status);
    }
    section
        .push(text(lang.alias_hint()).size(10.5).color(theme::SOFT))
        .into()
}

/// MTP / DFlash2 草稿的下载状态：缺文件时和「主模型未下载」一样提示并给出下载入口。
fn draft_status<'a>(app: &'a App) -> Option<Element<'a, Message>> {
    let lang = app.lang();
    if !app.selected_profile().drafting.needs_drafter() {
        return None;
    }
    if let Some(error) = app.draft_check_error() {
        return Some(
            text(lang.draft_check_failed().replace("{error}", error))
                .size(11.0)
                .color(theme::WARNING)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
                .into(),
        );
    }
    if app.draft_check_pending() {
        return Some(
            text(lang.draft_checking())
                .size(11.0)
                .color(theme::SOFT)
                .into(),
        );
    }
    let plan = app.selected_draft_plan()?;
    if plan.blocks_start() {
        // 以解析后的选择为准：DFlash2 缺失时引擎会暂时退回 MTP，但不能因此提示 MTP。
        let draft = if plan.download_drafter() == "dflash2" {
            lang.drafting_dflash()
        } else {
            lang.drafting_mtp()
        };
        let label = lang.draft_download_needed().replace("{draft}", draft);
        return Some(
            container(
                row![
                    text(label)
                        .size(11.5)
                        .color(theme::WARNING)
                        .width(Length::Fill)
                        .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                    small(lang.action_download(), Message::BeginDownload),
                ]
                .spacing(8)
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
            .width(Length::Fill)
            .into(),
        );
    }
    if !plan.serves {
        return Some(
            text(lang.draft_unsupported())
                .size(11.0)
                .color(theme::WARNING)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
                .into(),
        );
    }
    plan.ready.then(|| {
        text(lang.draft_ready())
            .size(10.5)
            .color(theme::ACCENT)
            .into()
    })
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
        .style(theme::pick)
        .menu_style(theme::pick_menu),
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
        components::section_title(lang.section_service()),
        row![scope, port, token].spacing(10),
        text(lang.token_hint()).size(10.5).color(theme::SOFT),
    ]
    .spacing(8)
    .into()
}

fn args_section(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let profile = app.selected_profile();

    let head = components::section_head(
        lang.extra_args(),
        components::small_icon(icons::PLUS, lang.add_extra_arg(), Message::AddArg),
    );

    let mut list = column![].spacing(6);
    if profile.user_args.is_empty() {
        list = list.push(text(lang.no_extra_args()).size(11.0).color(theme::SOFT));
    } else {
        for (index, arg) in profile.user_args.iter().enumerate() {
            list = list.push(
                row![
                    text_input(lang.arg_key_placeholder(), &arg.key)
                        .on_input(move |value| Message::ArgKey(index, value))
                        .padding(5)
                        .size(11.5)
                        .font(crate::fonts::mono())
                        .style(theme::input)
                        .width(Length::FillPortion(1)),
                    text_input(lang.arg_value_placeholder(), &arg.value)
                        .on_input(move |value| Message::ArgValue(index, value))
                        .padding(5)
                        .size(11.5)
                        .font(crate::fonts::mono())
                        .style(theme::input)
                        .width(Length::FillPortion(1)),
                    components::icon_button(
                        icons::CLOSE,
                        lang.action_remove(),
                        Message::RequestRemoveArg(index),
                    ),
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

/// 上游各家族的可选上下文（`strata_cli.launch.catalog.contexts_for` 与
/// `setup.CONTEXTS`）；目录里查不到的模型用通用列表。
fn context_options_for(family: Option<&str>) -> Vec<u32> {
    match family {
        // Qwen4：原生 1M，官方菜单到 1M（qwen4_fit.CONTEXTS）。
        Some("qwen4-35b-a3b") => vec![8192, 32768, 65536, 131072, 262144, 524288, 1048576],
        // Hy4-Flash：.strata 与 GGUF 两套菜单的并集。
        Some("hy4-flash") => vec![8192, 16384, 32768, 65536, 131072],
        Some("inkling-2-mini" | "ling-3.2-air") => {
            vec![8192, 32768, 65536, 131072, 262144]
        }
        _ => vec![8192, 32768, 65536, 131072, 204800, 262144, 393216, 524288],
    }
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

/// 下拉的显示值：config/drafters.json 关掉某种草稿方式时，旧配置回退到仍可用的方式。
fn drafting_label_for(app: &App, lang: &Lang, drafting: Drafting) -> &'static str {
    match drafting {
        Drafting::Mtp if !app.mtp_available() => {
            if app.dflash_available() {
                lang.drafting_dflash()
            } else {
                lang.drafting_off()
            }
        }
        Drafting::DFlash if !app.dflash_available() => {
            if app.mtp_available() {
                lang.drafting_mtp()
            } else {
                lang.drafting_off()
            }
        }
        Drafting::Auto if !app.mtp_available() => {
            if app.dflash_available() {
                lang.drafting_dflash()
            } else {
                lang.drafting_off()
            }
        }
        Drafting::Auto if !app.dflash_available() => {
            if app.mtp_available() {
                lang.drafting_mtp()
            } else {
                lang.drafting_off()
            }
        }
        other => drafting_label(lang, other),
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
