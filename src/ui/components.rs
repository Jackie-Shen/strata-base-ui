//! 复用控件：卡片、徽标、按钮、字段、分隔线与状态点。

use iced::widget::{Space, button, column, container, row, text, text_input};
use iced::{Background, Border, Element, Length, Padding};

use crate::app::{Message, PathTarget};
use crate::i18n::Lang;
use crate::model::Tone;
use crate::theme;

pub fn panel<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .style(theme::panel)
        .padding(18)
        .width(Length::Fill)
        .into()
}

pub fn accent_panel<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .style(theme::accent_panel)
        .padding(18)
        .width(Length::Fill)
        .into()
}

pub fn neutral_panel<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .style(theme::neutral_panel)
        .padding(18)
        .width(Length::Fill)
        .into()
}

pub fn readout<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .style(theme::readout)
        .padding(13)
        .width(Length::Fill)
        .into()
}

pub fn dot<'a>(color: iced::Color) -> Element<'a, Message> {
    container(Space::new())
        .width(Length::Fixed(8.0))
        .height(Length::Fixed(8.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(color)),
            border: Border {
                color: iced::Color::TRANSPARENT,
                width: 0.0,
                radius: 4.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

pub fn tone_color(tone: Tone) -> iced::Color {
    match tone {
        Tone::Success => theme::SUCCESS,
        Tone::Warning => theme::WARNING,
        Tone::Danger => theme::DANGER,
        Tone::Neutral => theme::SOFT,
        Tone::Accent => theme::ACCENT,
    }
}

pub fn badge<'a>(label: impl Into<String>, tone: Tone) -> Element<'a, Message> {
    let (fg, bg, edge) = match tone {
        Tone::Success => (
            iced::Color::from_rgb8(0xB6, 0xF4, 0xCF),
            iced::Color::from_rgb8(0x1D, 0x33, 0x29),
            iced::Color::from_rgb8(0x3C, 0x6A, 0x55),
        ),
        Tone::Warning => (
            iced::Color::from_rgb8(0xE7, 0xC9, 0x8F),
            iced::Color::from_rgb8(0x2A, 0x23, 0x18),
            iced::Color::from_rgb8(0x65, 0x52, 0x3A),
        ),
        Tone::Danger => (
            iced::Color::from_rgb8(0xFF, 0xC0, 0xB8),
            iced::Color::from_rgb8(0x38, 0x2C, 0x32),
            iced::Color::from_rgb8(0x6B, 0x48, 0x4D),
        ),
        Tone::Neutral => (
            iced::Color::from_rgb8(0xAA, 0xBC, 0xC4),
            iced::Color::from_rgb8(0x1E, 0x27, 0x2C),
            iced::Color::from_rgb8(0x3D, 0x50, 0x58),
        ),
        Tone::Accent => (
            iced::Color::from_rgb8(0xB6, 0xF4, 0xCF),
            iced::Color::from_rgb8(0x1D, 0x33, 0x29),
            iced::Color::from_rgb8(0x3C, 0x6A, 0x55),
        ),
    };

    container(text(label.into()).size(10.5).color(fg))
        .padding(Padding::from([1.0, 7.0]))
        .style(move |_| container::Style {
            background: Some(Background::Color(bg)),
            border: Border {
                color: edge,
                width: 1.0,
                radius: 20.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

pub fn primary<'a>(label: impl Into<String>, message: Message) -> Element<'a, Message> {
    button(text(label.into()).size(13.0))
        .padding(Padding::from([6.0, 13.0]))
        .style(theme::primary())
        .on_press(message)
        .into()
}

pub fn primary_maybe<'a>(
    label: impl Into<String>,
    message: Option<Message>,
) -> Element<'a, Message> {
    button(text(label.into()).size(13.0))
        .padding(Padding::from([6.0, 13.0]))
        .style(theme::primary())
        .on_press_maybe(message)
        .into()
}

pub fn secondary<'a>(label: impl Into<String>, message: Message) -> Element<'a, Message> {
    button(text(label.into()).size(13.0))
        .padding(Padding::from([6.0, 12.0]))
        .style(theme::secondary())
        .on_press(message)
        .into()
}

pub fn secondary_maybe<'a>(
    label: impl Into<String>,
    message: Option<Message>,
) -> Element<'a, Message> {
    button(text(label.into()).size(13.0))
        .padding(Padding::from([6.0, 12.0]))
        .style(theme::secondary())
        .on_press_maybe(message)
        .into()
}

pub fn danger<'a>(label: impl Into<String>, message: Message) -> Element<'a, Message> {
    button(text(label.into()).size(13.0))
        .padding(Padding::from([6.0, 12.0]))
        .style(theme::danger())
        .on_press(message)
        .into()
}

pub fn danger_maybe<'a>(
    label: impl Into<String>,
    message: Option<Message>,
) -> Element<'a, Message> {
    button(text(label.into()).size(13.0))
        .padding(Padding::from([6.0, 12.0]))
        .style(theme::danger())
        .on_press_maybe(message)
        .into()
}

pub fn small<'a>(label: impl Into<String>, message: Message) -> Element<'a, Message> {
    button(text(label.into()).size(11.5))
        .padding(Padding::from([3.0, 9.0]))
        .style(theme::secondary())
        .on_press(message)
        .into()
}

pub fn small_maybe<'a>(label: impl Into<String>, message: Option<Message>) -> Element<'a, Message> {
    button(text(label.into()).size(11.5))
        .padding(Padding::from([3.0, 9.0]))
        .style(theme::secondary())
        .on_press_maybe(message)
        .into()
}

pub fn ghost<'a>(label: impl Into<String>, message: Message) -> Element<'a, Message> {
    button(text(label.into()).size(12.5))
        .padding(Padding::from([4.0, 8.0]))
        .style(theme::ghost())
        .on_press(message)
        .into()
}

pub fn field<'a>(
    label: impl Into<String>,
    control: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    column![
        text(label.into())
            .size(12.0)
            .color(iced::Color::from_rgb8(0xC3, 0xCE, 0xD4)),
        control.into(),
    ]
    .spacing(5)
    .width(Length::Fill)
    .into()
}

pub fn directory_control<'a>(
    lang: &Lang,
    placeholder: &'a str,
    value: &str,
    edit: impl Fn(String) -> Message + 'a,
    target: PathTarget,
    restore: Option<Message>,
) -> Element<'a, Message> {
    let mut controls = row![
        text_input(placeholder, value)
            .on_input(edit)
            .padding(8)
            .size(12)
            .font(crate::fonts::mono())
            .style(theme::input)
            .width(Length::Fill),
        small(lang.action_choose_dir(), Message::PickPath(target)),
    ]
    .spacing(8)
    .align_y(iced::Alignment::Center);
    if let Some(restore) = restore {
        controls = controls.push(small(lang.action_restore_default(), restore));
    }
    controls.into()
}

pub fn section_title<'a>(label: impl Into<String>) -> Element<'a, Message> {
    text(label.into())
        .size(11.0)
        .font(crate::fonts::mono())
        .color(iced::Color::from_rgb8(0x9F, 0xB4, 0xA8))
        .into()
}

pub fn section_head<'a>(
    label: impl Into<String>,
    right: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    row![
        section_title(label),
        Space::new().width(Length::Fill),
        right.into()
    ]
    .align_y(iced::Alignment::Center)
    .into()
}

pub fn divider<'a>() -> Element<'a, Message> {
    iced::widget::rule::horizontal(1)
        .style(theme::separator)
        .into()
}

pub fn meta<'a>(lines: impl Into<String>) -> Element<'a, Message> {
    text(lines.into())
        .size(11.5)
        .color(theme::MUTED)
        .width(Length::Fill)
        .into()
}

pub fn value<'a>(label: impl Into<String>) -> Element<'a, Message> {
    text(label.into())
        .size(13.0)
        .font(crate::fonts::semibold())
        .color(theme::TEXT)
        .into()
}
