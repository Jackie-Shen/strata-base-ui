//! 复用控件：卡片、徽标、按钮、字段、分隔线与状态点。

use std::time::Duration;

use iced::widget::{Space, button, column, container, row, svg, text, text_input, tooltip};
use iced::{Background, Border, Color, Element, Length, Padding};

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

fn dot_sized<'a>(color: Color, size: f32) -> Element<'a, Message> {
    container(Space::new())
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_| container::Style {
            background: Some(Background::Color(color)),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: (size / 2.0).into(),
            },
            ..container::Style::default()
        })
        .into()
}

pub fn dot<'a>(color: Color) -> Element<'a, Message> {
    dot_sized(color, 8.0)
}

/// 状态点外加一圈同色光晕：状态不只靠颜色区分，远处也能看出当前相位。
pub fn status_dot<'a>(tone: Tone) -> Element<'a, Message> {
    let color = tone_color(tone);
    container(dot(color))
        .padding(4.0)
        .style(move |_| container::Style {
            background: Some(Background::Color(Color { a: 0.16, ..color })),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 8.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

pub fn tone_color(tone: Tone) -> Color {
    match tone {
        Tone::Success => theme::SUCCESS,
        Tone::Warning => theme::WARNING,
        Tone::Danger => theme::DANGER,
        Tone::Neutral => theme::SOFT,
        Tone::Accent => theme::ACCENT,
    }
}

fn badge_colors(tone: Tone) -> (Color, Color, Color) {
    match tone {
        Tone::Success | Tone::Accent => (
            Color::from_rgb8(0xB6, 0xF4, 0xCF),
            Color::from_rgb8(0x1D, 0x33, 0x29),
            Color::from_rgb8(0x3C, 0x6A, 0x55),
        ),
        Tone::Warning => (
            Color::from_rgb8(0xE7, 0xC9, 0x8F),
            Color::from_rgb8(0x2A, 0x23, 0x18),
            Color::from_rgb8(0x65, 0x52, 0x3A),
        ),
        Tone::Danger => (
            Color::from_rgb8(0xFF, 0xC0, 0xB8),
            Color::from_rgb8(0x38, 0x2C, 0x32),
            Color::from_rgb8(0x6B, 0x48, 0x4D),
        ),
        Tone::Neutral => (
            Color::from_rgb8(0xAA, 0xBC, 0xC4),
            Color::from_rgb8(0x1E, 0x27, 0x2C),
            Color::from_rgb8(0x3D, 0x50, 0x58),
        ),
    }
}

fn badge_shell<'a>(content: Element<'a, Message>, tone: Tone) -> Element<'a, Message> {
    let (_, bg, edge) = badge_colors(tone);
    container(content)
        .padding(Padding::from([2.0, 8.0]))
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

pub fn badge<'a>(label: impl Into<String>, tone: Tone) -> Element<'a, Message> {
    let (fg, _, _) = badge_colors(tone);
    badge_shell(text(label.into()).size(10.5).color(fg).into(), tone)
}

/// 带状态点的徽标：用于相位、任务、引擎状态这类需要一眼扫读的地方。
pub fn status_badge<'a>(label: impl Into<String>, tone: Tone) -> Element<'a, Message> {
    let (fg, _, _) = badge_colors(tone);
    badge_shell(
        row![
            dot_sized(tone_color(tone), 6.0),
            text(label.into()).size(10.5).color(fg),
        ]
        .spacing(5)
        .align_y(iced::Alignment::Center)
        .into(),
        tone,
    )
}

fn labeled_button<'a>(
    glyph: Option<(&'static [u8], Color)>,
    label: String,
    text_size: f32,
    padding: Padding,
    style: impl Fn(&iced::Theme, button::Status) -> button::Style + 'a,
    message: Option<Message>,
) -> Element<'a, Message> {
    let label = text(label).size(text_size);
    let content: Element<'a, Message> = match glyph {
        Some((bytes, color)) => row![icon(bytes, text_size + 1.0, color), label]
            .spacing(6)
            .align_y(iced::Alignment::Center)
            .into(),
        None => label.into(),
    };

    button(content)
        .padding(padding)
        .style(style)
        .on_press_maybe(message)
        .into()
}

pub fn primary<'a>(label: impl Into<String>, message: Message) -> Element<'a, Message> {
    labeled_button(
        None,
        label.into(),
        13.0,
        Padding::from([6.0, 13.0]),
        theme::primary(),
        Some(message),
    )
}

pub fn primary_maybe<'a>(
    label: impl Into<String>,
    message: Option<Message>,
) -> Element<'a, Message> {
    labeled_button(
        None,
        label.into(),
        13.0,
        Padding::from([6.0, 13.0]),
        theme::primary(),
        message,
    )
}

/// 主按钮 + 图标：用于页面上唯一的主操作。
pub fn primary_icon<'a>(
    bytes: &'static [u8],
    label: impl Into<String>,
    message: Message,
) -> Element<'a, Message> {
    primary_icon_maybe(bytes, label, Some(message))
}

pub fn primary_icon_maybe<'a>(
    bytes: &'static [u8],
    label: impl Into<String>,
    message: Option<Message>,
) -> Element<'a, Message> {
    labeled_button(
        Some((bytes, theme::ON_ACCENT)),
        label.into(),
        13.0,
        Padding::from([6.0, 13.0]),
        theme::primary(),
        message,
    )
}

pub fn secondary<'a>(label: impl Into<String>, message: Message) -> Element<'a, Message> {
    labeled_button(
        None,
        label.into(),
        13.0,
        Padding::from([6.0, 12.0]),
        theme::secondary(),
        Some(message),
    )
}

pub fn secondary_maybe<'a>(
    label: impl Into<String>,
    message: Option<Message>,
) -> Element<'a, Message> {
    labeled_button(
        None,
        label.into(),
        13.0,
        Padding::from([6.0, 12.0]),
        theme::secondary(),
        message,
    )
}

pub fn secondary_icon_maybe<'a>(
    bytes: &'static [u8],
    label: impl Into<String>,
    message: Option<Message>,
) -> Element<'a, Message> {
    labeled_button(
        Some((bytes, theme::MUTED)),
        label.into(),
        13.0,
        Padding::from([6.0, 12.0]),
        theme::secondary(),
        message,
    )
}

pub fn danger<'a>(label: impl Into<String>, message: Message) -> Element<'a, Message> {
    labeled_button(
        None,
        label.into(),
        13.0,
        Padding::from([6.0, 12.0]),
        theme::danger(),
        Some(message),
    )
}

/// 危险按钮 + 图标：停止、删除这类会中断当前状态的操作。
pub fn danger_icon_maybe<'a>(
    bytes: &'static [u8],
    label: impl Into<String>,
    message: Option<Message>,
) -> Element<'a, Message> {
    labeled_button(
        Some((bytes, Color::from_rgb8(0xFF, 0xC0, 0xB8))),
        label.into(),
        13.0,
        Padding::from([6.0, 12.0]),
        theme::danger(),
        message,
    )
}

pub fn small<'a>(label: impl Into<String>, message: Message) -> Element<'a, Message> {
    labeled_button(
        None,
        label.into(),
        11.5,
        Padding::from([3.0, 9.0]),
        theme::secondary(),
        Some(message),
    )
}

pub fn small_icon<'a>(
    bytes: &'static [u8],
    label: impl Into<String>,
    message: Message,
) -> Element<'a, Message> {
    labeled_button(
        Some((bytes, theme::MUTED)),
        label.into(),
        11.5,
        Padding::from([3.0, 9.0]),
        theme::secondary(),
        Some(message),
    )
}

pub fn small_icon_maybe<'a>(
    bytes: &'static [u8],
    label: impl Into<String>,
    message: Option<Message>,
) -> Element<'a, Message> {
    labeled_button(
        Some((bytes, theme::MUTED)),
        label.into(),
        11.5,
        Padding::from([3.0, 9.0]),
        theme::secondary(),
        message,
    )
}

/// 线性图标：尺寸与着色由调用处决定，图标本身只提供形状。
///
/// 尺寸取整：光栅按整数像素生成，而 12.5 这类小数尺寸的绘制框会让位图被重采样，
/// 1 px 粗的横竖笔画（例如“新建配置”的加号）可能整条消失。
pub fn icon<'a>(bytes: &'static [u8], size: f32, color: Color) -> Element<'a, Message> {
    let size = size.round();
    svg(svg::Handle::from_memory(bytes))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_, _| svg::Style { color: Some(color) })
        .into()
}

/// 悬浮说明：只补充操作含义，不承载状态。
pub fn with_tooltip<'a>(
    content: impl Into<Element<'a, Message>>,
    tip: impl Into<String>,
) -> Element<'a, Message> {
    tooltip(
        content,
        container(text(tip.into()).size(11.5).color(theme::TEXT))
            .style(theme::tooltip)
            .padding(Padding::from([5.0, 9.0])),
        tooltip::Position::Top,
    )
    .gap(6.0)
    .delay(Duration::from_millis(320))
    .into()
}

/// 方形图标按钮：始终带悬浮说明，避免只有图形时含义不明。
pub fn icon_button<'a>(
    bytes: &'static [u8],
    tip: impl Into<String>,
    message: Message,
) -> Element<'a, Message> {
    icon_button_maybe(bytes, tip, Some(message))
}

pub fn icon_button_maybe<'a>(
    bytes: &'static [u8],
    tip: impl Into<String>,
    message: Option<Message>,
) -> Element<'a, Message> {
    with_tooltip(
        button(icon(bytes, 15.0, theme::MUTED))
            .padding(Padding::from([5.0, 6.0]))
            .style(theme::icon_button())
            .on_press_maybe(message),
        tip,
    )
}

pub fn field<'a>(
    label: impl Into<String>,
    control: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    column![
        text(label.into()).size(12.0).color(theme::LABEL),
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
        small_icon(
            crate::icons::FOLDER,
            lang.action_choose_dir(),
            Message::PickPath(target)
        ),
    ]
    .spacing(8)
    .align_y(iced::Alignment::Center);
    if let Some(restore) = restore {
        controls = controls.push(small(lang.action_restore_default(), restore));
    }
    controls.into()
}

/// 行内提示条：图标 + 文案（+ 可选操作）。警告与说明统一用它，不再混用裸彩色文字。
pub fn notice<'a>(
    tone: Tone,
    message: impl Into<String>,
    action: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let (fg, bg, edge) = badge_colors(tone);
    let glyph = match tone {
        Tone::Warning | Tone::Danger => crate::icons::ALERT,
        _ => crate::icons::INFO,
    };
    let mut line = row![
        icon(glyph, 14.0, tone_color(tone)),
        text(message.into())
            .size(11.5)
            .color(fg)
            .width(Length::Fill)
            .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
    ]
    .spacing(8)
    .align_y(iced::Alignment::Center);
    if let Some(action) = action {
        line = line.push(action);
    }
    container(line)
        .style(move |_| container::Style {
            background: Some(Background::Color(bg)),
            border: Border {
                color: edge,
                width: 1.0,
                radius: theme::RADIUS_BUTTON.into(),
            },
            ..container::Style::default()
        })
        .padding(Padding::from([6.0, 10.0]))
        .width(Length::Fill)
        .into()
}

/// 眉标：等宽小字，用来给分区一个可扫读的标签。
pub fn kicker<'a>(label: impl Into<String>) -> Element<'a, Message> {
    text(label.into())
        .size(10.0)
        .font(crate::fonts::mono())
        .color(theme::SOFT)
        .into()
}

pub fn section_title<'a>(label: impl Into<String>) -> Element<'a, Message> {
    text(label.into())
        .size(11.0)
        .font(crate::fonts::mono())
        .color(Color::from_rgb8(0x9F, 0xB4, 0xA8))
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
