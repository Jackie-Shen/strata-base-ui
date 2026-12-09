//! 引擎：目录设置 + 按引擎族分组的版本列表，切换与回滚只在族内生效。

use iced::widget::{Space, column, container, row, text, text_input};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Message, PathTarget};
use crate::model::{EngineFamily, EngineState, EngineVersion, Tone};
use crate::theme;
use crate::ui::components::{self, badge, divider, small};

pub fn view(app: &App) -> Element<'_, Message> {
    let lang = app.lang();

    let mut body = column![
        page_head(app),
        directory_panel(app),
        Space::new().height(Length::Fixed(12.0)),
    ]
    .spacing(0);

    for family in app.engines.iter() {
        body = body.push(family_card(app, family));
        body = body.push(Space::new().height(Length::Fixed(12.0)));
    }

    if app.engines.is_empty() {
        body = body.push(
            container(text(lang.engine_empty()).size(12.0).color(theme::SOFT))
                .style(theme::panel)
                .padding(18)
                .width(Length::Fill),
        );
    }

    body.width(Length::Fill).into()
}

fn page_head(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    row![
        column![
            text(lang.engines_eyebrow())
                .size(9.5)
                .font(crate::fonts::mono())
                .color(theme::SOFT),
            text(lang.engines_title())
                .size(27.0)
                .font(crate::fonts::semibold())
                .color(theme::TEXT),
            text(lang.engines_desc())
                .size(11.5)
                .color(theme::MUTED)
                .width(Length::Fill),
        ]
        .spacing(2),
        row![
            crate::ui::locale_toggle(app),
            small(lang.check_source(), Message::CheckUpdates),
        ]
        .spacing(7),
    ]
    .align_y(Alignment::Start)
    .padding(Padding {
        top: 0.0,
        right: 0.0,
        bottom: 14.0,
        left: 0.0,
    })
    .into()
}

fn directory_panel(app: &App) -> Element<'_, Message> {
    let lang = app.lang();

    let head = column![
        text("ENGINE DIRECTORY")
            .size(9.5)
            .font(crate::fonts::mono())
            .color(theme::SOFT),
        text(lang.engine_directory())
            .size(17.0)
            .font(crate::fonts::semibold())
            .color(theme::TEXT),
        text(lang.engine_dir_hint()).size(11.0).color(theme::MUTED),
    ]
    .spacing(2)
    .width(Length::Fill);

    let controls = row![
        text_input("D:\\Strata\\components", &app.settings.engine_dir)
            .on_input(Message::EngineDir)
            .padding(7)
            .size(12.0)
            .font(crate::fonts::mono())
            .style(theme::input)
            .width(Length::Fill),
        small(
            lang.action_choose_dir(),
            Message::PickPath(PathTarget::EngineDir)
        ),
        small(lang.action_restore_default(), Message::RestoreEngineDir),
    ]
    .spacing(7)
    .align_y(Alignment::Center);

    container(column![head, controls].spacing(11))
        .style(theme::panel)
        .padding(18)
        .width(Length::Fill)
        .into()
}

fn family_card<'a>(app: &App, family: &'a EngineFamily) -> Element<'a, Message> {
    let lang = app.lang();

    let eyebrow = if family.shared {
        "SHARED ENGINE · FAMILY QWEN"
    } else {
        "MODEL ENGINE · SHAPE Q4_LITE"
    };
    let family_name = match family.component.as_str() {
        "strata-engine" => lang.engine_family_qwen(),
        "strata-q4-lite" => lang.engine_family_q4_lite(),
        _ => family.name.as_str(),
    };

    let mut head_actions = row![].spacing(7).align_y(Alignment::Center);
    if let Some(value) = &family.badge {
        head_actions = head_actions.push(badge(value.clone(), Tone::Success));
    }
    if family
        .versions
        .iter()
        .any(|version| version.state == EngineState::Update)
    {
        head_actions = head_actions.push(badge(lang.label_update_available(), Tone::Warning));
    }
    head_actions = head_actions.push(small(lang.action_check_update(), Message::CheckUpdates));

    let head = row![
        column![
            text(eyebrow)
                .size(9.5)
                .font(crate::fonts::mono())
                .color(theme::SOFT),
            row![
                text(family_name)
                    .size(17.0)
                    .font(crate::fonts::semibold())
                    .color(theme::TEXT),
                text(format!("{} {}", lang.component(), family.component))
                    .size(10.5)
                    .font(crate::fonts::mono())
                    .color(theme::SOFT),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            text(&family.description).size(11.5).color(theme::MUTED),
        ]
        .spacing(2)
        .width(Length::Fill),
        head_actions,
    ]
    .align_y(Alignment::Start);

    let mut rows = column![].spacing(0);
    for (version_index, version) in family.versions.iter().enumerate() {
        if version_index > 0 {
            rows = rows.push(divider());
        }
        rows = rows.push(version_row(app, family.shared, version));
    }

    let foot = row![
        text(
            lang.installed_versions().replace(
                "{n}",
                &family
                    .versions
                    .iter()
                    .filter(|v| v.state != EngineState::Update)
                    .count()
                    .to_string(),
            )
        )
        .size(11.0)
        .color(theme::SOFT),
        text("·").size(11.0).color(theme::SOFT),
        text(format!("{:.1} GB", family_gb(family)))
            .size(11.0)
            .color(theme::SOFT),
        Space::new().width(Length::Fill),
        text(
            lang.used_by_profiles()
                .replace("{n}", &family.used_by.to_string())
        )
        .size(11.0)
        .color(theme::SOFT),
    ]
    .spacing(7)
    .align_y(Alignment::Center);

    container(column![head, divider(), rows, divider(), foot].spacing(11))
        .style(theme::panel)
        .padding(18)
        .width(Length::Fill)
        .into()
}

fn version_row<'a>(app: &App, shared: bool, version: &'a EngineVersion) -> Element<'a, Message> {
    let lang = app.lang();

    let tone = match version.state {
        EngineState::Active => Tone::Success,
        EngineState::Update => Tone::Accent,
        EngineState::Retained => Tone::Neutral,
    };

    let badge_label = match version.state {
        EngineState::Active => lang.label_active(),
        EngineState::Update => lang.label_update_available(),
        EngineState::Retained => lang.label_retained(),
    };

    let mut version_line = row![
        text(&version.version)
            .size(14.0)
            .font(crate::fonts::mono())
            .color(theme::TEXT),
        badge(badge_label, tone),
        text(&version.detail).size(11.0).color(theme::SOFT),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if version.state == EngineState::Update {
        version_line = version_line.push(text(&version.size).size(10.5).color(theme::SOFT));
    }

    let actions: Element<'a, Message> = match version.state {
        EngineState::Update => row![
            small(
                lang.view_plan(),
                Message::OpenDialog(crate::app::Dialog::UpdatePlan)
            ),
            components::primary(lang.download_install(), Message::InstallUpdate),
        ]
        .spacing(6)
        .into(),
        EngineState::Active => row![small(
            lang.verify_files(),
            Message::VerifyEngine(version.raw.clone()),
        )]
        .into(),
        EngineState::Retained => row![
            small(
                lang.rollback_to(),
                Message::UseEngine(version.raw.clone(), shared),
            ),
            small(
                lang.delete_old(),
                Message::RequestRemoveEngine(version.raw.clone()),
            ),
        ]
        .spacing(6)
        .into(),
    };

    row![
        column![
            version_line,
            text(&version.note).size(11.0).color(theme::MUTED),
        ]
        .spacing(3)
        .width(Length::Fill),
        actions,
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .padding(Padding::from([9.0, 0.0]))
    .into()
}

fn family_gb(family: &EngineFamily) -> f32 {
    family
        .versions
        .iter()
        .filter(|v| v.state != EngineState::Update)
        .map(|v| {
            v.size
                .trim_end_matches(" GB")
                .trim_end_matches(" MB")
                .parse::<f32>()
                .unwrap_or(0.0)
                * if v.size.contains("MB") { 0.001 } else { 1.0 }
        })
        .sum()
}
