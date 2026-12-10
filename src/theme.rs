//! 语义色板与统一控件样式。
//!
//! 颜色取自 DESIGN.md §9 的暗色语义令牌；组件不写散落颜色。
//! 间距、圆角、阴影和控件状态也集中在这里，页面只负责组合。

use std::f32::consts::PI;

use iced::widget::{
    button, checkbox, container, overlay::menu, pick_list, progress_bar, rule, scrollable,
    text_input,
};
use iced::{Background, Border, Color, Gradient, Shadow, Theme, Vector, gradient};

pub const CANVAS: Color = Color::from_rgb8(0x10, 0x14, 0x18);
pub const SURFACE: Color = Color::from_rgb8(0x18, 0x1E, 0x24);
pub const RAISED: Color = Color::from_rgb8(0x23, 0x2B, 0x33);
pub const INPUT: Color = Color::from_rgb8(0x14, 0x1D, 0x24);
pub const BUTTON: Color = Color::from_rgb8(0x29, 0x35, 0x41);

pub const TEXT: Color = Color::from_rgb8(0xF3, 0xF6, 0xF8);
pub const MUTED: Color = Color::from_rgb8(0xB2, 0xBE, 0xC9);
pub const SOFT: Color = Color::from_rgb8(0x8C, 0x9A, 0xA6);
/// 表单标签：比次级文字亮一档，保证 4.5:1 的正文对比度。
pub const LABEL: Color = Color::from_rgb8(0xC3, 0xCE, 0xD4);

pub const BORDER: Color = Color::from_rgb8(0x43, 0x51, 0x60);
pub const BORDER_SOFT: Color = Color::from_rgb8(0x35, 0x43, 0x4E);
pub const FOCUS: Color = Color::from_rgb8(0x81, 0xBF, 0xFF);

pub const ACCENT: Color = Color::from_rgb8(0x48, 0xD5, 0xA3);
pub const ON_ACCENT: Color = Color::from_rgb8(0x08, 0x27, 0x1C);
pub const ACCENT_BORDER: Color = Color::from_rgb8(0x3F, 0x6A, 0x56);

pub const SUCCESS: Color = Color::from_rgb8(0x66, 0xD9, 0xA5);
pub const WARNING: Color = Color::from_rgb8(0xF5, 0xC5, 0x6C);
pub const DANGER: Color = Color::from_rgb8(0xFF, 0x91, 0x91);

pub const BLUE: Color = Color::from_rgb8(0x8B, 0xBD, 0xE6);
pub const BLUE_DIM: Color = Color::from_rgb8(0x54, 0x89, 0xB0);

/// 进度条与迷你趋势的轨道色。
pub const TRACK: Color = Color::from_rgb8(0x2D, 0x3A, 0x45);

pub const RADIUS_CARD: f32 = 14.0;
pub const RADIUS_BUTTON: f32 = 8.0;
pub const RADIUS_OVERLAY: f32 = 20.0;

/// 线性渐变背景。角度约定同 CSS：`0` 向上，`PI / 2` 向右，`PI` 向下。
fn linear(angle: f32, stops: &[(f32, Color)]) -> Background {
    let mut gradient = gradient::Linear::new(angle);
    for (offset, color) in stops {
        gradient = gradient.add_stop(*offset, *color);
    }
    Background::Gradient(Gradient::Linear(gradient))
}

pub fn card_shadow() -> Shadow {
    Shadow {
        color: Color::from_rgba(0.0, 0.0, 0.0, 0.26),
        offset: Vector::new(0.0, 4.0),
        blur_radius: 12.0,
    }
}

pub fn overlay_shadow() -> Shadow {
    Shadow {
        color: Color::from_rgba(0.0, 0.0, 0.0, 0.5),
        offset: Vector::new(0.0, 18.0),
        blur_radius: 60.0,
    }
}

/// 主按钮的轻微光晕：让唯一的强调色在暗色界面上有落点。
fn accent_shadow() -> Shadow {
    Shadow {
        color: Color::from_rgba(0.28, 0.84, 0.64, 0.22),
        offset: Vector::new(0.0, 2.0),
        blur_radius: 8.0,
    }
}

/// 窗口底色。
pub fn canvas(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(CANVAS)),
        ..container::Style::default()
    }
}

/// 普通卡片：自上而下略微变暗，边界比控件更轻。
pub fn panel(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(linear(
            PI,
            &[(0.0, Color::from_rgb8(0x1A, 0x21, 0x28)), (1.0, SURFACE)],
        )),
        border: Border {
            color: BORDER_SOFT,
            width: 1.0,
            radius: RADIUS_CARD.into(),
        },
        shadow: card_shadow(),
        text_color: Some(TEXT),
        ..container::Style::default()
    }
}

/// 次级卡片/内嵌读板。
pub fn readout(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(INPUT)),
        border: Border {
            color: BORDER_SOFT,
            width: 1.0,
            radius: 10.0.into(),
        },
        text_color: Some(TEXT),
        ..container::Style::default()
    }
}

/// 强调卡片（服务条 / 运行快照）。
pub fn accent_panel(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(linear(
            1.82,
            &[
                (0.0, Color::from_rgb8(0x21, 0x3A, 0x34)),
                (0.58, Color::from_rgb8(0x1B, 0x2C, 0x2A)),
                (1.0, Color::from_rgb8(0x1C, 0x2D, 0x2D)),
            ],
        )),
        border: Border {
            color: Color::from_rgb8(0x46, 0x65, 0x5B),
            width: 1.0,
            radius: RADIUS_CARD.into(),
        },
        shadow: card_shadow(),
        text_color: Some(TEXT),
        ..container::Style::default()
    }
}

/// 非就绪状态的服务条改用中性边框。
pub fn neutral_panel(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(linear(
            1.82,
            &[
                (0.0, Color::from_rgb8(0x20, 0x2B, 0x34)),
                (1.0, Color::from_rgb8(0x1C, 0x25, 0x2D)),
            ],
        )),
        border: Border {
            color: Color::from_rgb8(0x46, 0x55, 0x63),
            width: 1.0,
            radius: RADIUS_CARD.into(),
        },
        shadow: card_shadow(),
        text_color: Some(TEXT),
        ..container::Style::default()
    }
}

/// 侧栏：自上而下的轻微渐变，右侧由布局补一条分隔线。
pub fn sidebar(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(linear(
            PI,
            &[
                (0.0, Color::from_rgb8(0x1A, 0x24, 0x2C)),
                (1.0, Color::from_rgb8(0x15, 0x1D, 0x24)),
            ],
        )),
        border: Border {
            color: BORDER_SOFT,
            width: 0.0,
            radius: 0.0.into(),
        },
        text_color: Some(TEXT),
        ..container::Style::default()
    }
}

/// 侧栏与内容区之间的竖向分隔线。
pub fn hairline(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BORDER_SOFT)),
        ..container::Style::default()
    }
}

pub fn status_bar(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::from_rgb8(0x19, 0x22, 0x29))),
        border: Border {
            color: BORDER_SOFT,
            width: 0.0,
            radius: 0.0.into(),
        },
        text_color: Some(MUTED),
        ..container::Style::default()
    }
}

pub fn dialog(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(linear(
            PI,
            &[
                (0.0, Color::from_rgb8(0x22, 0x2E, 0x38)),
                (1.0, Color::from_rgb8(0x1E, 0x29, 0x32)),
            ],
        )),
        border: Border {
            color: Color::from_rgb8(0x53, 0x66, 0x77),
            width: 1.0,
            radius: RADIUS_OVERLAY.into(),
        },
        shadow: overlay_shadow(),
        text_color: Some(TEXT),
        ..container::Style::default()
    }
}

pub fn backdrop(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::from_rgba(0.03, 0.05, 0.07, 0.72))),
        ..container::Style::default()
    }
}

/// 右上角任务卡片：深色浮层 + 状态色描边。
pub fn task_card(accent: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(linear(
            PI,
            &[
                (0.0, Color::from_rgb8(0x1D, 0x27, 0x2E)),
                (1.0, Color::from_rgb8(0x1A, 0x22, 0x29)),
            ],
        )),
        border: Border {
            color: accent,
            width: 1.0,
            radius: RADIUS_CARD.into(),
        },
        shadow: overlay_shadow(),
        text_color: Some(TEXT),
        ..container::Style::default()
    }
}

pub fn toast(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::from_rgb8(0x24, 0x35, 0x41))),
        border: Border {
            color: Color::from_rgb8(0x53, 0x70, 0x80),
            width: 1.0,
            radius: 10.0.into(),
        },
        shadow: overlay_shadow(),
        text_color: Some(TEXT),
        ..container::Style::default()
    }
}

/// 悬浮说明：与浮层同一层级，但更轻。
pub fn tooltip(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::from_rgb8(0x26, 0x33, 0x3D))),
        border: Border {
            color: Color::from_rgb8(0x4C, 0x5F, 0x6E),
            width: 1.0,
            radius: RADIUS_BUTTON.into(),
        },
        shadow: overlay_shadow(),
        text_color: Some(TEXT),
        ..container::Style::default()
    }
}

/// 运行日志正文：比卡片更深一档，和上方的工具条区分开。
pub fn console(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::from_rgb8(0x0F, 0x15, 0x1B))),
        border: Border {
            color: BORDER_SOFT,
            width: 0.0,
            radius: 0.0.into(),
        },
        text_color: Some(TEXT),
        ..container::Style::default()
    }
}

/// Base URL 这类只读值的胶囊底板。
pub fn endpoint(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::from_rgb8(0x14, 0x1F, 0x22))),
        border: Border {
            color: Color::from_rgb8(0x40, 0x5A, 0x51),
            width: 1.0,
            radius: RADIUS_BUTTON.into(),
        },
        text_color: Some(TEXT),
        ..container::Style::default()
    }
}

fn button_style(
    background: Option<Color>,
    hover: Color,
    pressed: Color,
    text_color: Color,
    border_color: Color,
    hover_border: Color,
    border_width: f32,
    shadow: Option<Shadow>,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let (bg, txt, border, glow) = match status {
            button::Status::Active => (background, text_color, border_color, shadow),
            button::Status::Hovered => (Some(hover), text_color, hover_border, shadow),
            button::Status::Pressed => (Some(pressed), text_color, border_color, None),
            button::Status::Disabled => (
                background.map(|c| Color { a: c.a * 0.45, ..c }),
                Color {
                    a: 0.5,
                    ..text_color
                },
                Color {
                    a: 0.4,
                    ..border_color
                },
                None,
            ),
        };

        button::Style {
            background: bg.map(Background::Color),
            text_color: txt,
            border: Border {
                color: border,
                width: border_width,
                radius: RADIUS_BUTTON.into(),
            },
            shadow: glow.unwrap_or_default(),
            snap: true,
        }
    }
}

pub fn primary() -> impl Fn(&Theme, button::Status) -> button::Style {
    button_style(
        Some(ACCENT),
        Color::from_rgb8(0xA8, 0xF2, 0xD1),
        Color::from_rgb8(0x3C, 0xB8, 0x8C),
        ON_ACCENT,
        ACCENT,
        Color::from_rgb8(0xA8, 0xF2, 0xD1),
        1.0,
        Some(accent_shadow()),
    )
}

pub fn secondary() -> impl Fn(&Theme, button::Status) -> button::Style {
    button_style(
        Some(BUTTON),
        Color::from_rgb8(0x35, 0x46, 0x54),
        Color::from_rgb8(0x2A, 0x38, 0x44),
        TEXT,
        Color::from_rgb8(0x46, 0x56, 0x64),
        Color::from_rgb8(0x60, 0x76, 0x86),
        1.0,
        None,
    )
}

pub fn danger() -> impl Fn(&Theme, button::Status) -> button::Style {
    button_style(
        Some(Color::from_rgb8(0x38, 0x2C, 0x32)),
        Color::from_rgb8(0x52, 0x38, 0x3E),
        Color::from_rgb8(0x44, 0x2D, 0x33),
        Color::from_rgb8(0xFF, 0xC0, 0xB8),
        Color::from_rgb8(0x6B, 0x48, 0x4D),
        Color::from_rgb8(0x9C, 0x5B, 0x63),
        1.0,
        None,
    )
}

/// 方形图标按钮：默认无底，悬停时给出边界。
pub fn icon_button() -> impl Fn(&Theme, button::Status) -> button::Style {
    button_style(
        None,
        Color::from_rgb8(0x27, 0x35, 0x40),
        Color::from_rgb8(0x2E, 0x3D, 0x49),
        MUTED,
        Color::TRANSPARENT,
        Color::from_rgb8(0x4A, 0x5B, 0x69),
        1.0,
        None,
    )
}

pub fn nav(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    let (background, hover, text_color, border) = if active {
        (
            Some(Color::from_rgb8(0x23, 0x3A, 0x36)),
            Color::from_rgb8(0x2A, 0x45, 0x40),
            Color::from_rgb8(0xCB, 0xF7, 0xE2),
            ACCENT_BORDER,
        )
    } else {
        (
            None,
            Color::from_rgb8(0x23, 0x31, 0x3B),
            MUTED,
            Color::TRANSPARENT,
        )
    };

    move |_theme, status| {
        let bg = match status {
            button::Status::Active => background,
            button::Status::Hovered => Some(hover),
            button::Status::Pressed => Some(hover),
            button::Status::Disabled => background,
        };
        button::Style {
            background: bg.map(Background::Color),
            text_color,
            border: Border {
                color: border,
                width: 1.0,
                radius: RADIUS_BUTTON.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

pub fn profile_item(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    let (background, border, text_color) = if selected {
        (
            Color::from_rgb8(0x20, 0x36, 0x30),
            Color::from_rgb8(0x52, 0x79, 0x6B),
            Color::from_rgb8(0xEA, 0xF5, 0xEE),
        )
    } else {
        (
            Color::from_rgb8(0x16, 0x21, 0x2A),
            Color::from_rgb8(0x35, 0x45, 0x51),
            Color::from_rgb8(0xC7, 0xD2, 0xD8),
        )
    };

    move |_theme, status| {
        let (bg, edge) = match status {
            button::Status::Active => (background, border),
            button::Status::Hovered => (Color::from_rgb8(0x22, 0x31, 0x3A), border),
            button::Status::Pressed => (Color::from_rgb8(0x1B, 0x28, 0x30), border),
            button::Status::Disabled => (background, border),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color,
            border: Border {
                color: edge,
                width: 1.0,
                radius: 10.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

pub fn input(_theme: &Theme, status: text_input::Status) -> text_input::Style {
    let border_color = match status {
        text_input::Status::Focused { .. } => FOCUS,
        text_input::Status::Hovered => Color::from_rgb8(0x5B, 0x6E, 0x7D),
        text_input::Status::Disabled => BORDER_SOFT,
        text_input::Status::Active => Color::from_rgb8(0x4A, 0x5B, 0x69),
    };

    text_input::Style {
        background: Background::Color(INPUT),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: RADIUS_BUTTON.into(),
        },
        icon: MUTED,
        placeholder: SOFT,
        value: TEXT,
        selection: Color::from_rgba(0.30, 0.55, 0.85, 0.45),
    }
}

pub fn pick(_theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    let border_color = match status {
        pick_list::Status::Opened { .. } => FOCUS,
        pick_list::Status::Hovered => Color::from_rgb8(0x5B, 0x6E, 0x7D),
        pick_list::Status::Active => Color::from_rgb8(0x4A, 0x5B, 0x69),
    };

    pick_list::Style {
        text_color: TEXT,
        placeholder_color: SOFT,
        handle_color: MUTED,
        background: Background::Color(INPUT),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: RADIUS_BUTTON.into(),
        },
    }
}

/// 下拉菜单：与卡片同一层级，选中项沿用导航的强调底色。
pub fn pick_menu(_theme: &Theme) -> menu::Style {
    menu::Style {
        background: Background::Color(Color::from_rgb8(0x1C, 0x25, 0x2D)),
        border: Border {
            color: Color::from_rgb8(0x4A, 0x5B, 0x69),
            width: 1.0,
            radius: 10.0.into(),
        },
        text_color: TEXT,
        selected_text_color: Color::from_rgb8(0xCB, 0xF7, 0xE2),
        selected_background: Background::Color(Color::from_rgb8(0x23, 0x3A, 0x36)),
        shadow: overlay_shadow(),
    }
}

pub fn checkbox_style(_theme: &Theme, status: checkbox::Status) -> checkbox::Style {
    let (is_checked, hovered) = match status {
        checkbox::Status::Active { is_checked } => (is_checked, false),
        checkbox::Status::Hovered { is_checked } => (is_checked, true),
        checkbox::Status::Disabled { is_checked } => (is_checked, false),
    };

    let border_color = if is_checked {
        ACCENT
    } else if hovered {
        Color::from_rgb8(0x5B, 0x6E, 0x7D)
    } else {
        BORDER
    };

    checkbox::Style {
        background: Background::Color(if is_checked { ACCENT } else { INPUT }),
        icon_color: ON_ACCENT,
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 5.0.into(),
        },
        text_color: Some(TEXT),
    }
}

pub fn bar(color: Color) -> impl Fn(&Theme) -> progress_bar::Style {
    move |_theme| progress_bar::Style {
        background: Background::Color(TRACK),
        bar: Background::Color(color),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 10.0.into(),
        },
    }
}

/// 容量条：左暗右亮，方向与“已用”增长方向一致。
pub fn bar_gradient(from: Color, to: Color) -> impl Fn(&Theme) -> progress_bar::Style {
    move |_theme| progress_bar::Style {
        background: Background::Color(TRACK),
        bar: linear(PI / 2.0, &[(0.0, from), (1.0, to)]),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 10.0.into(),
        },
    }
}

pub fn separator(_theme: &Theme) -> rule::Style {
    rule::Style {
        color: BORDER_SOFT,
        radius: 0.0.into(),
        fill_mode: rule::FillMode::Full,
        snap: true,
    }
}

pub fn scroll(_theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let scroller = match status {
        scrollable::Status::Active { .. } => Color::from_rgb8(0x3F, 0x4E, 0x5A),
        scrollable::Status::Hovered { .. } => Color::from_rgb8(0x55, 0x68, 0x77),
        scrollable::Status::Dragged { .. } => Color::from_rgb8(0x6C, 0x81, 0x92),
    };

    let rail = scrollable::Rail {
        background: None,
        border: Border::default(),
        scroller: scrollable::Scroller {
            background: Background::Color(scroller),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 4.0.into(),
            },
        },
    };

    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: rail,
        horizontal_rail: rail,
        gap: None,
        auto_scroll: scrollable::AutoScroll {
            background: Background::Color(RAISED),
            border: Border::default(),
            shadow: card_shadow(),
            icon: TEXT,
        },
    }
}

/// 页面标题。
pub fn h1<'a>(label: impl iced::widget::text::IntoFragment<'a>) -> iced::widget::Text<'a> {
    iced::widget::text(label)
        .size(27.0)
        .font(crate::fonts::semibold())
        .color(TEXT)
}

pub fn h2<'a>(label: impl iced::widget::text::IntoFragment<'a>) -> iced::widget::Text<'a> {
    iced::widget::text(label)
        .size(17.0)
        .font(crate::fonts::semibold())
        .color(TEXT)
}

pub fn h3<'a>(label: impl iced::widget::text::IntoFragment<'a>) -> iced::widget::Text<'a> {
    iced::widget::text(label)
        .size(14.0)
        .font(crate::fonts::semibold())
        .color(TEXT)
}
