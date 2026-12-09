//! 日志与诊断：运行时、模型状态与有界控制台输出。

use iced::widget::{Space, column, container, rich_text, row, scrollable, span, text};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Message};
use crate::model::{LogLevel, ServicePhase, Tone, fmt_duration};
use crate::theme;
use crate::ui::components::{badge, divider};

pub fn view(app: &App) -> Element<'_, Message> {
    let diagnostics: Element<'_, Message> = if app.settings.window_width < 1000.0 {
        column![cli_panel(app), model_panel(app)].spacing(12).into()
    } else {
        row![cli_panel(app), model_panel(app)]
            .spacing(12)
            .align_y(Alignment::Start)
            .into()
    };
    column![diagnostics, console(app)]
        .spacing(12)
        .width(Length::Fill)
        .into()
}

fn cli_panel(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let (state, tone) = match app.cli_state {
        crate::app::CliState::Ready => (lang.cli_healthy(), Tone::Success),
        crate::app::CliState::Missing | crate::app::CliState::Error => {
            (lang.cli_missing(), Tone::Danger)
        }
        crate::app::CliState::Checking => (lang.cli_checking(), Tone::Neutral),
    };

    container(
        column![
            row![
                text("RUNTIME")
                    .size(9.5)
                    .font(crate::fonts::mono())
                    .color(theme::SOFT),
                Space::new().width(Length::Fill),
                badge(state, tone),
            ]
            .align_y(Alignment::Center),
            text(lang.cli_status())
                .size(17.0)
                .font(crate::fonts::semibold())
                .color(theme::TEXT),
            divider(),
            status_row(
                lang.cli_version(),
                &if app.cli.is_some() {
                    format!("v{}", app.cli_short_version())
                } else {
                    "—".to_owned()
                },
            ),
            status_row(lang.cli_runtime_label(), lang.private_python()),
            status_row(lang.cli_entry(), &compact_path(&app.cli_entry())),
            status_row(
                lang.cli_exit(),
                &if app.cli.is_some() {
                    lang.success().to_owned()
                } else {
                    lang.no_data().to_owned()
                },
            ),
        ]
        .spacing(9),
    )
    .style(theme::panel)
    .padding(18)
    .width(Length::FillPortion(1))
    .into()
}

fn model_panel(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let profile = app
        .runtime_profile()
        .unwrap_or_else(|| app.selected_profile());
    let phase_tone = app.phase.tone();
    let phase = super::phase_label(&lang, app.phase);

    container(
        column![
            row![
                text("MODEL")
                    .size(9.5)
                    .font(crate::fonts::mono())
                    .color(theme::SOFT),
                Space::new().width(Length::Fill),
                badge(phase, phase_tone),
            ]
            .align_y(Alignment::Center),
            text(lang.model_status())
                .size(17.0)
                .font(crate::fonts::semibold())
                .color(theme::TEXT),
            divider(),
            status_row(lang.model_config(), &profile.name),
            status_row(
                lang.model(),
                &format!("{} · {}", profile.model, profile.quant)
            ),
            status_row(
                lang.model_service(),
                &if app.phase == ServicePhase::Ready {
                    let url = app.client_base_url().unwrap_or_else(|| "—".to_owned());
                    if app.telemetry_fresh() {
                        format!("{url} · {}", fmt_duration(app.uptime_secs))
                    } else {
                        url
                    }
                } else {
                    lang.no_data().to_owned()
                },
            ),
            status_row(
                lang.model_engine(),
                &if app.phase.is_ready() && !app.engine_version.is_empty() {
                    format!("v{}", app.engine_version)
                } else {
                    lang.no_data().to_owned()
                },
            ),
        ]
        .spacing(9),
    )
    .style(theme::panel)
    .padding(18)
    .width(Length::FillPortion(1))
    .into()
}

/// 诊断页只展示入口路径的尾部，完整路径仍会出现在运行日志里。
fn compact_path(path: &str) -> String {
    let parts: Vec<&str> = path
        .split(['\\', '/'])
        .filter(|part| !part.is_empty())
        .collect();
    if path.chars().count() <= 48 || parts.len() <= 3 {
        return path.to_owned();
    }
    format!("…\\{}", parts[parts.len() - 3..].join("\\"))
}

fn status_row<'a>(label: &'a str, value: &str) -> Element<'a, Message> {
    row![
        text(label)
            .size(11.5)
            .color(theme::SOFT)
            .width(Length::Fixed(106.0)),
        text(value.to_owned())
            .size(12.0)
            .color(theme::TEXT)
            .width(Length::Fill)
            .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
    ]
    .spacing(8)
    .align_y(Alignment::Start)
    .padding(Padding::from([4.0, 0.0]))
    .into()
}

fn console(app: &App) -> Element<'_, Message> {
    let lang = app.lang();

    let mut lines = Vec::with_capacity(app.logs.len() * 4);
    for line in &app.logs {
        lines.push(span(format!("{:9}", line.time)).color(theme::SOFT));
        lines.push(span(format!("{:6}", level_label(line.level))).color(level_color(line.level)));
        lines.push(
            span(line.text.as_str()).color(if line.level == LogLevel::Command {
                theme::ACCENT
            } else {
                theme::TEXT
            }),
        );
        lines.push(span("\n"));
    }

    if app.logs.is_empty() {
        lines.push(span(lang.logs_empty()).color(theme::SOFT));
    } else {
        lines.pop();
    }
    let lines = rich_text::<(), Message, _, _>(lines)
        .font(crate::fonts::mono())
        .size(12)
        .line_height(1.4)
        .width(Length::Fill)
        .wrapping(iced::widget::text::Wrapping::WordOrGlyph);

    let head = row![
        text(lang.console_title())
            .size(17.0)
            .font(crate::fonts::semibold())
            .color(theme::TEXT),
        badge(lang.live_logs(), Tone::Neutral),
        Space::new().width(Length::Fill),
        super::components::small_maybe(
            lang.action_copy(),
            (!app.logs.is_empty()).then_some(Message::CopyLogs)
        ),
        super::components::small_maybe(
            lang.action_clear(),
            (!app.logs.is_empty()).then_some(Message::ClearLogs)
        ),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    container(
        column![
            container(head)
                .style(|_| container::Style {
                    background: Some(iced::Background::Color(iced::Color::from_rgb8(
                        0x15, 0x1B, 0x20,
                    ))),
                    ..container::Style::default()
                })
                .padding(Padding::from([10.0, 16.0]))
                .width(Length::Fill),
            scrollable(container(lines).padding(Padding::from([10.0, 16.0])))
                .style(theme::scroll)
                .anchor_bottom()
                .height(Length::Fixed(
                    (app.settings.window_height - 418.0).clamp(200.0, 640.0)
                )),
        ]
        .spacing(0),
    )
    .style(theme::panel)
    .padding(0)
    .width(Length::Fill)
    .into()
}

fn level_label(level: LogLevel) -> &'static str {
    match level {
        LogLevel::Info => "INFO",
        LogLevel::Warn => "WARN",
        LogLevel::Ok => "OK",
        LogLevel::Error => "ERR",
        LogLevel::Ready => "READY",
        LogLevel::Command => "$",
    }
}

fn level_color(level: LogLevel) -> iced::Color {
    match level {
        LogLevel::Info => theme::BLUE,
        LogLevel::Warn => theme::WARNING,
        LogLevel::Ok => theme::SUCCESS,
        LogLevel::Error => theme::DANGER,
        LogLevel::Ready => theme::ACCENT,
        LogLevel::Command => theme::ACCENT,
    }
}

#[cfg(test)]
mod tests {
    use super::compact_path;

    #[test]
    fn compact_path_keeps_the_tail() {
        let full = r"example-package\cli\components\control\0.1.78\bin\strata.cmd";
        assert_eq!(compact_path(full), r"…\0.1.78\bin\strata.cmd");
        assert_eq!(compact_path("—"), "—");
        assert_eq!(compact_path(r"D:\models\x.gguf"), r"D:\models\x.gguf");
    }
}
