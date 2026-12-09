//! 日志与诊断：运行时、模型状态与有界控制台输出。

use iced::widget::{Space, column, container, row, scrollable, text};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Message};
use crate::model::{LogLevel, Tone, fmt_duration};
use crate::theme;
use crate::ui::components::{badge, divider, small};

pub fn view(app: &App) -> Element<'_, Message> {
    column![
        page_head(app),
        row![cli_panel(app), model_panel(app)]
            .spacing(12)
            .align_y(Alignment::Start),
        Space::new().height(Length::Fixed(12.0)),
        console(app),
    ]
    .width(Length::Fill)
    .into()
}

fn page_head(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    row![
        column![
            text(lang.logs_eyebrow())
                .size(9.5)
                .font(crate::fonts::mono())
                .color(theme::SOFT),
            text(lang.logs_title())
                .size(27.0)
                .font(crate::fonts::semibold())
                .color(theme::TEXT),
            text(lang.logs_desc()).size(11.5).color(theme::MUTED),
        ]
        .spacing(2),
        crate::ui::locale_toggle(app),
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
        .running_profile()
        .or_else(|| Some(app.selected_profile()))
        .expect("profile");

    let phase_tone = app.phase.tone();
    let phase = match app.phase {
        crate::model::ServicePhase::Ready => lang.service_ready(),
        crate::model::ServicePhase::Unready => lang.service_unready(),
        crate::model::ServicePhase::Starting => lang.service_starting(),
        crate::model::ServicePhase::Stopping => lang.service_stopping(),
        crate::model::ServicePhase::Stopped => lang.service_stopped(),
        crate::model::ServicePhase::NotConfigured => lang.service_not_configured(),
        crate::model::ServicePhase::External => lang.service_external(),
        crate::model::ServicePhase::Unknown => lang.service_unknown(),
    };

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
                &if app.phase.is_ready() {
                    format!(
                        "{} · {} · {}",
                        if app.phase == crate::model::ServicePhase::Ready {
                            lang.service_ready()
                        } else {
                            lang.service_unready()
                        },
                        app.client_base_url().unwrap_or_else(|| "—".to_owned()),
                        fmt_duration(app.uptime_secs)
                    )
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

    let mut lines = column![].spacing(1);
    for line in &app.logs {
        let color = level_color(line.level);
        let mut line_row = row![].spacing(10).align_y(Alignment::Start);
        if !line.time.is_empty() {
            line_row = line_row.push(
                text(&line.time)
                    .size(11.0)
                    .font(crate::fonts::mono())
                    .color(theme::SOFT)
                    .width(Length::Fixed(58.0)),
            );
        } else {
            line_row = line_row.push(Space::new().width(Length::Fixed(58.0)));
        }
        line_row = line_row.push(
            text(level_label(line.level))
                .size(11.0)
                .font(crate::fonts::mono())
                .color(color)
                .width(Length::Fixed(46.0)),
        );
        line_row = line_row.push(
            text(&line.text)
                .size(11.5)
                .font(crate::fonts::mono())
                .color(if line.level == LogLevel::Command {
                    theme::ACCENT
                } else {
                    iced::Color::from_rgb8(0xC7, 0xD4, 0xCC)
                }),
        );
        lines = lines.push(line_row);
    }

    if app.logs.is_empty() {
        lines = lines.push(text("—").size(12.0).color(theme::SOFT));
    }

    let head = row![
        text(lang.console_title())
            .size(17.0)
            .font(crate::fonts::semibold())
            .color(theme::TEXT),
        badge(lang.live_logs(), Tone::Neutral),
        Space::new().width(Length::Fill),
        small(lang.action_copy(), Message::CopyLogs),
        small(lang.action_clear(), Message::ClearLogs),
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
                .height(Length::Fixed(240.0)),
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
        let full = r"C:\Users\shenz\AppData\Local\Strata\components\control\0.1.78\bin\strata.cmd";
        assert_eq!(compact_path(full), r"…\0.1.78\bin\strata.cmd");
        assert_eq!(compact_path("—"), "—");
        assert_eq!(compact_path(r"D:\models\x.gguf"), r"D:\models\x.gguf");
    }
}
