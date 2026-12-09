//! 首启向导：只保留模型目录与引擎目录两项。

use iced::widget::{column, container, row, text, text_input};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Message, PathTarget};
use crate::model::Tone;
use crate::theme;
use crate::ui::components::{self, badge, divider, small};

pub fn view(app: &App) -> Element<'_, Message> {
    let lang = app.lang();

    let head = row![
        column![
            text(lang.setup_eyebrow())
                .size(9.5)
                .font(crate::fonts::mono())
                .color(theme::SOFT),
            text(lang.setup_title())
                .size(27.0)
                .font(crate::fonts::semibold())
                .color(theme::TEXT),
            text(lang.setup_desc())
                .size(11.5)
                .color(theme::MUTED)
                .width(Length::Fill),
        ]
        .spacing(2),
        row![
            badge(lang.setup_two_items(), Tone::Neutral),
            crate::ui::locale_toggle(app),
        ]
        .spacing(8),
    ]
    .align_y(Alignment::Start)
    .padding(Padding {
        top: 0.0,
        right: 0.0,
        bottom: 14.0,
        left: 0.0,
    });

    let step1 = step(
        "1",
        lang.model_location(),
        lang.default_directory(),
        lang.model_dir_hint(),
        text_input("D:\\Models\\Strata", &app.setup.model_dir)
            .on_input(Message::SetupModelDir)
            .padding(7)
            .size(12.0)
            .font(crate::fonts::mono())
            .style(theme::input)
            .width(Length::Fill),
        Message::PickPath(PathTarget::SetupModel),
        lang.action_choose_dir(),
        lang.action_restore_default(),
        Message::RestoreSetupModelDir,
    );

    let step2 = step(
        "2",
        lang.engine_location(),
        lang.default_directory(),
        lang.setup_engine_dir_hint(),
        text_input("D:\\Strata\\components", &app.setup.engine_dir)
            .on_input(Message::SetupEngineDir)
            .padding(7)
            .size(12.0)
            .font(crate::fonts::mono())
            .style(theme::input)
            .width(Length::Fill),
        Message::PickPath(PathTarget::SetupEngine),
        lang.action_choose_dir(),
        lang.action_restore_default(),
        Message::RestoreSetupEngineDir,
    );

    let foot = row![
        text(lang.setup_foot_hint())
            .size(11.0)
            .color(theme::SOFT)
            .width(Length::Fill),
        small(lang.skip(), Message::SkipSetup),
        components::primary(lang.save_enter_models(), Message::SaveSetup),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let panel = container(column![step1, divider(), step2, divider(), foot].spacing(0))
        .style(theme::panel)
        .padding(0)
        .width(Length::Fill);

    column![head, panel].width(Length::Fill).into()
}

fn step<'a>(
    number: &'a str,
    title: &'a str,
    badge_label: &'a str,
    hint: &'a str,
    input: impl Into<Element<'a, Message>>,
    choose_message: Message,
    choose_label: &'a str,
    restore_label: &'a str,
    restore_message: Message,
) -> Element<'a, Message> {
    let number = container(
        text(number.to_owned())
            .size(11.0)
            .font(crate::fonts::mono())
            .color(iced::Color::from_rgb8(0xB2, 0xEF, 0xD2)),
    )
    .width(Length::Fixed(28.0))
    .height(Length::Fixed(28.0))
    .center_x(Length::Fixed(28.0))
    .center_y(Length::Fixed(28.0))
    .style(|_| container::Style {
        background: Some(iced::Background::Color(iced::Color::from_rgb8(
            0x23, 0x3A, 0x33,
        ))),
        border: iced::Border {
            color: iced::Color::from_rgb8(0x4B, 0x6D, 0x61),
            width: 1.0,
            radius: 14.0.into(),
        },
        ..container::Style::default()
    });

    row![
        number,
        column![
            row![
                text(title)
                    .size(17.0)
                    .font(crate::fonts::semibold())
                    .color(theme::TEXT),
                badge(badge_label, Tone::Neutral),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            text(hint).size(11.5).color(theme::MUTED),
            row![
                input.into(),
                small(choose_label, choose_message),
                small(restore_label, restore_message),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
        ]
        .spacing(5)
        .width(Length::Fill),
    ]
    .spacing(14)
    .align_y(Alignment::Start)
    .padding(Padding::from([16.0, 20.0]))
    .width(Length::Fill)
    .into()
}
