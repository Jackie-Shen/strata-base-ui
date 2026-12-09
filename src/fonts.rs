//! 字体选择：系统 Segoe UI / 微软雅黑 UI 回退，控制台使用 Consolas。

use iced::Font;

pub const UI_FAMILY: &str = "Microsoft YaHei UI";
pub const MONO_FAMILY: &str = "Consolas";

pub const fn regular() -> Font {
    Font::with_name(UI_FAMILY)
}

pub const fn semibold() -> Font {
    Font {
        weight: iced::font::Weight::Semibold,
        ..Font::with_name(UI_FAMILY)
    }
}

pub const fn mono() -> Font {
    Font::with_name(MONO_FAMILY)
}
