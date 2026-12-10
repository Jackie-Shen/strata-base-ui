//! 概览：本机服务条 + 合并后的运行指标卡。

use iced::widget::{Space, canvas, column, container, pick_list, progress_bar, row, stack, text};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Message};
use crate::i18n::Lang;
use crate::icons;
use crate::model::*;
use crate::theme;
use crate::ui::chart::{SparkChart, ThroughputChart};
use crate::ui::components::{self, badge, divider, primary_icon_maybe, secondary_icon_maybe};

pub fn view(app: &App) -> Element<'_, Message> {
    let readings: Element<'_, Message> = if app.settings.window_width < 1020.0 {
        column![throughput_card(app), memory_card(app)]
            .spacing(12)
            .into()
    } else {
        row![throughput_card(app), memory_card(app)]
            .spacing(12)
            .into()
    };
    column![service_strip(app), metrics_panel(app, readings)]
        .spacing(12)
        .width(Length::Fill)
        .into()
}

pub(super) fn header_action(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    if app.cli.is_some() {
        return components::small_icon_maybe(
            icons::REFRESH,
            lang.action_refresh(),
            (!app.engine_busy).then_some(Message::RefreshEngines),
        );
    }
    if !cfg!(debug_assertions) {
        return badge(
            if app.cli_state == crate::app::CliState::Checking {
                lang.cli_checking()
            } else {
                lang.cli_missing()
            },
            Tone::Neutral,
        );
    }
    let options: Vec<&'static str> = Scenario::ALL
        .iter()
        .map(|scenario| scenario_label(&lang, *scenario))
        .collect();
    let selected = scenario_label(&lang, app.scenario);

    pick_list(options, Some(selected), move |value| {
        Message::SetScenario(scenario_from_label(&Lang::new(app.locale), value))
    })
    .text_size(12)
    .padding([5, 8])
    .style(theme::pick)
    .menu_style(theme::pick_menu)
    .width(Length::Fixed(150.0))
    .into()
}

fn scenario_label(lang: &Lang, scenario: Scenario) -> &'static str {
    match scenario {
        Scenario::Ready => lang.scenario_ready(),
        Scenario::Empty => lang.scenario_empty(),
        Scenario::Stopped => lang.scenario_stopped(),
        Scenario::Loading => lang.scenario_loading(),
        Scenario::External => lang.scenario_external(),
        Scenario::Unknown => lang.scenario_unknown(),
    }
}

fn scenario_from_label(lang: &Lang, label: &str) -> Scenario {
    Scenario::ALL
        .into_iter()
        .find(|scenario| scenario_label(lang, *scenario) == label)
        .unwrap_or(Scenario::Ready)
}

fn service_strip(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let ready = app.phase == ServicePhase::Ready;
    let tone = app.phase.tone();
    let title = match app.phase {
        ServicePhase::NotConfigured => lang.service_not_configured(),
        ServicePhase::Stopped => lang.service_stopped(),
        ServicePhase::Starting => lang.service_starting(),
        ServicePhase::Stopping => lang.service_stopping(),
        ServicePhase::Ready => lang.service_ready(),
        ServicePhase::Unready => lang.service_unready(),
        ServicePhase::External => lang.service_external(),
        ServicePhase::Unknown => lang.service_unknown(),
    };

    let profile = app
        .runtime_profile()
        .unwrap_or_else(|| app.selected_profile());
    let quick_start = app.quick_start_profile();

    let active = matches!(
        app.phase,
        ServicePhase::Starting
            | ServicePhase::Ready
            | ServicePhase::Unready
            | ServicePhase::Stopping
    );
    let subtitle = if app.phase == ServicePhase::External && !app.external_model.is_empty() {
        format!("{} · {}", app.external_model, lang.service_external())
    } else if active {
        format!(
            "{} · {} · {}",
            profile.model,
            profile.quant,
            if profile.scope == Scope::Local {
                "127.0.0.1"
            } else {
                lang.label_lan()
            }
        )
    } else if matches!(
        app.phase,
        ServicePhase::Stopped | ServicePhase::NotConfigured
    ) && let Some((_, profile)) = quick_start
    {
        format!("{}：{}", lang.service_next_profile(), profile.name)
    } else {
        match app.phase {
            ServicePhase::NotConfigured => lang.service_not_configured_hint(),
            ServicePhase::Stopped => lang.service_stopped_hint(),
            ServicePhase::External => lang.service_external_hint(),
            ServicePhase::Unknown => lang.service_unknown_hint(),
            _ => lang.service_stopped_hint(),
        }
        .to_owned()
    };

    let endpoint = container(
        row![
            text("BASE URL")
                .size(9.0)
                .font(crate::fonts::mono())
                .color(theme::SOFT),
            text(app.client_base_url().unwrap_or_else(|| "—".to_owned()))
                .size(12.0)
                .font(crate::fonts::mono())
                .color(theme::TEXT),
            components::icon_button(icons::COPY, lang.action_copy(), Message::CopyBaseUrl),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .style(theme::endpoint)
    .padding(Padding {
        top: 2.0,
        right: 4.0,
        bottom: 2.0,
        left: 10.0,
    });

    let connect = secondary_icon_maybe(
        icons::LINK,
        lang.action_connect(),
        ready.then_some(Message::OpenDialog(crate::app::Dialog::Connect)),
    );

    let action = match app.phase {
        ServicePhase::Ready | ServicePhase::Unready => components::danger_icon_maybe(
            icons::STOP,
            lang.action_pause(),
            Some(Message::ServiceAction),
        ),
        ServicePhase::External | ServicePhase::Starting | ServicePhase::Stopping => {
            primary_icon_maybe(icons::PLAY, lang.action_start(), None)
        }
        _ => {
            if quick_start.is_some() {
                primary_icon_maybe(
                    icons::PLAY,
                    lang.action_start(),
                    Some(Message::ServiceAction),
                )
            } else {
                primary_icon_maybe(
                    icons::ARROW_RIGHT,
                    lang.nav_models(),
                    Some(Message::ServiceAction),
                )
            }
        }
    };

    let main = row![
        row![
            components::status_dot(tone),
            column![
                text(title)
                    .size(19.0)
                    .font(crate::fonts::semibold())
                    .color(theme::TEXT),
                text(subtitle)
                    .size(12.0)
                    .color(theme::MUTED)
                    .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
            ]
            .spacing(3)
            .width(Length::Fill),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
        action,
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let facts = row![
        fact(
            lang.fact_model(),
            if ready {
                profile.model.clone()
            } else {
                "—".into()
            }
        ),
        vertical(),
        fact(
            lang.fact_quant(),
            if ready {
                profile.quant.clone()
            } else {
                "—".into()
            }
        ),
        vertical(),
        fact(
            lang.fact_context(),
            if ready {
                profile.context_label()
            } else {
                "—".into()
            }
        ),
        vertical(),
        fact(
            lang.fact_engine(),
            if ready && !app.engine_version.is_empty() {
                format!("v{}", app.engine_version)
            } else {
                "—".into()
            }
        ),
        vertical(),
        fact(
            lang.fact_uptime(),
            if ready && app.telemetry_fresh() {
                fmt_duration(app.uptime_secs)
            } else {
                "—".into()
            }
        ),
    ]
    .spacing(8);

    let mut content = column![main].spacing(12);
    if ready {
        content = content
            .push(
                row![endpoint, connect]
                    .spacing(8)
                    .align_y(Alignment::Center),
            )
            .push(divider())
            .push(facts);
    }

    if ready {
        components::accent_panel(content)
    } else {
        components::neutral_panel(content)
    }
}

fn fact<'a>(label: &'a str, value: String) -> Element<'a, Message> {
    column![
        text(label)
            .size(9.5)
            .font(crate::fonts::mono())
            .color(iced::Color::from_rgb8(0x8B, 0xA4, 0x97)),
        text(value)
            .size(13.0)
            .font(crate::fonts::semibold())
            .color(theme::TEXT)
            .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
    ]
    .spacing(3)
    .width(Length::Fill)
    .into()
}

fn vertical<'a>() -> Element<'a, Message> {
    container(Space::new())
        .width(Length::Fixed(1.0))
        .height(Length::Fixed(30.0))
        .style(|_| container::Style {
            background: Some(iced::Background::Color(iced::Color::from_rgba(
                1.0, 1.0, 1.0, 0.06,
            ))),
            ..container::Style::default()
        })
        .into()
}

fn throughput_card(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let ready = app.phase == ServicePhase::Ready && app.telemetry_fresh();
    let throughput = &app.metrics.throughput;
    let has_samples = ready && !throughput.samples.is_empty();

    let chart = canvas(ThroughputChart {
        samples: &throughput.samples,
        revision: app.chart_revision,
        available: has_samples,
        decode_label: lang.decode_label(),
        prefill_label: lang.prefill_label(),
    })
    .width(Length::Fill)
    .height(Length::Fixed(if app.settings.window_width < 1020.0 {
        140.0
    } else {
        160.0
    }));

    // 没有有效样本时给出原因，而不是一张空网格。
    let chart: Element<'_, Message> = if has_samples {
        chart.into()
    } else {
        stack![
            chart,
            container(
                text(lang.sample_unavailable())
                    .size(11.5)
                    .color(theme::SOFT)
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
        ]
        .into()
    };

    let head = row![
        text(lang.throughput_title())
            .size(15.0)
            .font(crate::fonts::semibold())
            .color(theme::TEXT),
        Space::new().width(Length::Fill),
        text(lang.chart_hint()).size(10.0).color(theme::SOFT),
    ]
    .align_y(Alignment::Start);

    let legend = row![
        legend_item(
            theme::ACCENT,
            lang.decode_label(),
            throughput.latest.decode.map(|value| format!("{value:.1}")),
            lang.tok_s(),
            ready
        ),
        legend_item(
            theme::BLUE,
            lang.prefill_label(),
            throughput.latest.prefill.map(|value| format!("{value:.0}")),
            lang.tok_s(),
            ready
        ),
    ]
    .spacing(16)
    .align_y(Alignment::Center);

    let foot = row![
        text(lang.throughput_samples())
            .size(10.0)
            .font(crate::fonts::mono())
            .color(theme::SOFT),
        Space::new().width(Length::Fill),
        text(lang.latest_sample())
            .size(10.0)
            .font(crate::fonts::mono())
            .color(theme::SOFT),
    ]
    .align_y(Alignment::Center);

    container(column![head, legend, chart, foot].spacing(9))
        .style(theme::readout)
        .padding(12)
        .width(Length::FillPortion(3))
        .into()
}

fn metrics_panel<'a>(app: &'a App, readings: Element<'a, Message>) -> Element<'a, Message> {
    let lang = app.lang();
    let ready = app.phase == ServicePhase::Ready;
    let (phase, sample) = if ready {
        if app.telemetry_fresh() {
            (
                components::status_badge(lang.telemetry_live(), Tone::Success),
                lang.sample_hz(),
            )
        } else if app.last_telemetry_sample.is_some() {
            (
                components::status_badge(lang.label_stale(), Tone::Warning),
                lang.sample_hz(),
            )
        } else {
            (
                components::status_badge(lang.label_unknown(), Tone::Neutral),
                lang.sample_hz(),
            )
        }
    } else {
        (
            components::status_badge(lang.label_local_hardware(), Tone::Neutral),
            lang.sample_hz_local(),
        )
    };

    components::panel(
        column![
            row![
                column![
                    components::kicker(lang.telemetry()),
                    text(lang.runtime_metrics())
                        .size(17)
                        .font(crate::fonts::semibold())
                        .color(theme::TEXT),
                ]
                .spacing(2)
                .width(Length::Fill),
                text(sample).size(10.5).color(theme::SOFT),
                phase,
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            readings,
            divider(),
            session_stats(app),
        ]
        .spacing(12),
    )
}

fn legend_item<'a>(
    color: iced::Color,
    label: &'a str,
    value: Option<String>,
    unit: &'a str,
    ready: bool,
) -> Element<'a, Message> {
    row![
        container(Space::new())
            .width(Length::Fixed(12.0))
            .height(Length::Fixed(2.0))
            .style(move |_| container::Style {
                background: Some(iced::Background::Color(color)),
                border: iced::Border {
                    radius: 2.0.into(),
                    ..iced::Border::default()
                },
                ..container::Style::default()
            }),
        text(label).size(11.0).color(theme::MUTED),
        text(value.filter(|_| ready).unwrap_or_else(|| "—".to_owned()))
            .size(16.0)
            .font(crate::fonts::mono())
            .color(theme::TEXT),
        text(unit).size(9.5).color(theme::SOFT),
    ]
    .spacing(5)
    .align_y(Alignment::Center)
    .into()
}

fn session_stats(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let ready =
        app.phase == ServicePhase::Ready && app.telemetry_fresh() && app.metrics.has_session_stats;
    let metrics = &app.metrics;
    let dash = lang.no_data().to_owned();

    let cache_value = if ready {
        fmt_int(metrics.cached_tokens)
    } else {
        dash.clone()
    };
    let cache_rate = if ready {
        metrics
            .cache_rate()
            .map(|rate| format!("{:.0}%", rate * 100.0))
    } else {
        None
    };

    row![
        stat(
            lang.stat_requests(),
            if ready {
                fmt_int(metrics.requests)
            } else {
                dash.clone()
            },
            None
        ),
        vertical(),
        stat(
            lang.stat_total(),
            if ready {
                fmt_int(metrics.total_tokens())
            } else {
                dash.clone()
            },
            None
        ),
        vertical(),
        stat(
            lang.stat_input(),
            if ready {
                fmt_int(metrics.input_tokens)
            } else {
                dash.clone()
            },
            None
        ),
        vertical(),
        stat(
            lang.stat_output(),
            if ready {
                fmt_int(metrics.output_tokens)
            } else {
                dash.clone()
            },
            None
        ),
        vertical(),
        stat(lang.stat_cache(), cache_value, cache_rate),
    ]
    .spacing(0)
    .width(Length::Fill)
    .into()
}

fn stat<'a>(label: &'a str, value: String, extra: Option<String>) -> Element<'a, Message> {
    let mut line = row![
        text(value)
            .size(19.0)
            .font(crate::fonts::mono())
            .color(theme::TEXT)
    ];
    if let Some(extra) = extra {
        line = line.push(text(extra).size(10.0).color(theme::ACCENT));
    }

    column![
        text(label)
            .size(9.5)
            .font(crate::fonts::mono())
            .color(theme::SOFT),
        line.spacing(4).align_y(Alignment::Center),
    ]
    .spacing(2)
    .width(Length::Fill)
    .padding(Padding::from([0.0, 12.0]))
    .into()
}

fn memory_card(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let service_ready = app.phase == ServicePhase::Ready && app.telemetry_fresh();
    let metrics = &app.metrics;

    let ram_pct = (metrics.ram_used / metrics.ram_total.max(0.1) * 100.0).round();
    let vram_pct = (metrics.vram_used / metrics.vram_total.max(0.1) * 100.0).round();

    let ram = memory_row(
        lang.ram_label(),
        lang.whole_machine(),
        metrics.ram_used,
        metrics.ram_total,
        ram_pct,
        theme::BLUE_DIM,
        theme::BLUE,
        metrics.ram_total > 0.0 && (!app.phase.is_ready() || app.telemetry_fresh()),
        lang.used_suffix(),
        lang.total_capacity(),
    );

    let vram = memory_row(
        lang.vram_label(),
        &metrics.gpu,
        metrics.vram_used,
        metrics.vram_total,
        vram_pct,
        iced::Color::from_rgb8(0x3E, 0x9C, 0x7E),
        iced::Color::from_rgb8(0x8F, 0xE8, 0xC0),
        service_ready && metrics.vram_total > 0.0,
        lang.used_suffix(),
        lang.total_capacity(),
    );

    let pcie = column![
        row![
            text(lang.pcie_label())
                .size(12.0)
                .font(crate::fonts::semibold())
                .color(theme::TEXT),
            Space::new().width(Length::Fill),
            text(if service_ready && metrics.pcie_lanes > 0 {
                format!("{:.1} MB/s", metrics.pcie_mbps)
            } else {
                "—".to_owned()
            })
            .size(17.0)
            .font(crate::fonts::mono())
            .color(theme::TEXT),
        ]
        .align_y(Alignment::Center),
        canvas(SparkChart {
            values: &metrics.pcie_history,
            revision: app.chart_revision,
            live: service_ready,
        })
        .width(Length::Fill)
        .height(Length::Fixed(26.0)),
        text(if service_ready && metrics.pcie_lanes > 0 {
            lang.pcie_link()
                .replace("{gen}", &metrics.pcie_gen.to_string())
                .replace("{lane}", &metrics.pcie_lanes.to_string())
                .replace("{max}", &metrics.pcie_max_gen.to_string())
        } else {
            lang.pcie_idle_hint().to_owned()
        })
        .size(10.5)
        .color(theme::SOFT),
    ]
    .spacing(2);

    container(
        column![
            text(lang.memory_bus())
                .size(15.0)
                .font(crate::fonts::semibold())
                .color(theme::TEXT),
            ram,
            divider(),
            vram,
            divider(),
            pcie,
        ]
        .spacing(7),
    )
    .style(theme::readout)
    .padding(12)
    .width(Length::FillPortion(2))
    .into()
}

#[allow(clippy::too_many_arguments)]
fn memory_row<'a>(
    label: &'a str,
    detail: &'a str,
    used: f32,
    total: f32,
    pct: f32,
    color_from: iced::Color,
    color_to: iced::Color,
    used_known: bool,
    used_label: &'a str,
    total_label: &'a str,
) -> Element<'a, Message> {
    let has_total = total > 0.0;
    column![
        row![
            row![
                text(label)
                    .size(12.0)
                    .font(crate::fonts::semibold())
                    .color(theme::TEXT),
                text(detail).size(10.0).color(theme::SOFT),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
            Space::new().width(Length::Fill),
            text(if used_known {
                format!("{:.1}", used)
            } else {
                "—".to_owned()
            })
            .size(17.0)
            .font(crate::fonts::mono())
            .color(theme::TEXT),
            text(if has_total {
                format!("/ {:.0} GB", total)
            } else {
                String::new()
            })
            .size(10.0)
            .color(theme::SOFT),
        ]
        .align_y(Alignment::Center),
        progress_bar(0.0..=total.max(0.1), if used_known { used } else { 0.0 },)
            .girth(Length::Fixed(6.0))
            .style(theme::bar_gradient(color_from, color_to)),
        text(if used_known {
            format!("{pct:.0}% {used_label}")
        } else if has_total {
            format!("{} {:.0} GB", total_label, total)
        } else {
            "—".to_owned()
        })
        .size(10.0)
        .color(theme::SOFT),
    ]
    .spacing(4)
    .into()
}
