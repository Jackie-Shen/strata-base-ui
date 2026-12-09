//! 概览：本机服务条 + 合并后的运行指标卡。

use iced::widget::{Space, canvas, column, container, pick_list, progress_bar, row, text};
use iced::{Alignment, Element, Length};

use crate::app::{App, Message};
use crate::i18n::Lang;
use crate::model::*;
use crate::theme;
use crate::ui::chart::{SparkChart, ThroughputChart};
use crate::ui::components::{self, badge, divider, dot, primary_maybe, secondary_maybe};

pub fn view(app: &App) -> Element<'_, Message> {
    let lang = app.lang();

    column![
        page_head(app),
        service_strip(app),
        Space::new().height(Length::Fixed(12.0)),
        row![throughput_card(app), memory_card(app)]
            .spacing(12)
            .height(Length::Fixed(386.0)),
        Space::new().height(Length::Fixed(12.0)),
        text(lang.overview_note()).size(11.0).color(theme::SOFT),
    ]
    .spacing(0)
    .width(Length::Fill)
    .into()
}

fn page_head(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let options: Vec<&'static str> = Scenario::ALL
        .iter()
        .map(|scenario| scenario_label(&lang, *scenario))
        .collect();
    let selected = scenario_label(&lang, app.scenario);

    row![
        column![
            text(lang.overview_eyebrow())
                .size(9.5)
                .font(crate::fonts::mono())
                .color(theme::SOFT),
            text(lang.overview_title())
                .size(27.0)
                .font(crate::fonts::semibold())
                .color(theme::TEXT),
        ]
        .spacing(2),
        Space::new().width(Length::Fill),
        row![
            if app.cli.is_some() {
                components::small(lang.action_refresh(), Message::RefreshEngines)
            } else {
                container(
                    pick_list(options, Some(selected), move |value| {
                        Message::SetScenario(scenario_from_label(&Lang::new(app.locale), value))
                    })
                    .text_size(12)
                    .padding([5, 8])
                    .style(theme::pick)
                    .width(Length::Fixed(150.0)),
                )
                .style(theme::readout)
                .padding([2, 4])
                .into()
            },
            crate::ui::locale_toggle(app),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .align_y(Alignment::Center)
    .padding(iced::Padding {
        top: 0.0,
        right: 0.0,
        bottom: 14.0,
        left: 0.0,
    })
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
    let running = app.phase.is_ready();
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
        .running_profile()
        .or_else(|| Some(app.selected_profile()))
        .expect("profile exists");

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
            components::small_maybe(lang.action_copy(), ready.then(|| Message::CopyBaseUrl)),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .style(theme::readout)
    .padding(iced::Padding {
        top: 4.0,
        right: 6.0,
        bottom: 4.0,
        left: 9.0,
    });

    let connect = secondary_maybe(
        lang.action_connect(),
        ready.then_some(Message::OpenDialog(crate::app::Dialog::Connect)),
    );

    let action = match app.phase {
        ServicePhase::Ready | ServicePhase::Unready => {
            components::danger(lang.action_pause(), Message::ServiceAction)
        }
        ServicePhase::External => primary_maybe(lang.action_start(), None),
        ServicePhase::Starting | ServicePhase::Stopping => primary_maybe(lang.action_start(), None),
        _ => primary_maybe(lang.action_start(), Some(Message::ServiceAction)),
    };

    let main = row![
        row![
            dot(components::tone_color(tone)),
            column![
                text(title)
                    .size(19.0)
                    .font(crate::fonts::semibold())
                    .color(theme::TEXT),
                text(subtitle).size(12.0).color(theme::MUTED),
            ]
            .spacing(1),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
        Space::new().width(Length::Fill),
        endpoint,
        connect,
        action,
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let facts = row![
        fact(
            lang.fact_model(),
            if running {
                profile.model.clone()
            } else {
                "—".into()
            }
        ),
        vertical(),
        fact(
            lang.fact_quant(),
            if running {
                profile.quant.clone()
            } else {
                "—".into()
            }
        ),
        vertical(),
        fact(
            lang.fact_context(),
            if running {
                profile.context_label()
            } else {
                "—".into()
            }
        ),
        vertical(),
        fact(
            lang.fact_engine(),
            if running && !app.engine_version.is_empty() {
                format!("v{}", app.engine_version)
            } else if running {
                lang.label_running().into()
            } else {
                "—".into()
            }
        ),
        vertical(),
        fact(
            lang.fact_uptime(),
            if running {
                fmt_duration(app.uptime_secs)
            } else {
                "—".into()
            }
        ),
    ]
    .padding(iced::Padding {
        top: 10.0,
        right: 0.0,
        bottom: 0.0,
        left: 0.0,
    });

    let content = column![main, divider(), facts].spacing(11);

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
            .color(theme::TEXT),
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
    let ready = app.phase == ServicePhase::Ready;

    let decode_now = app.metrics.decode.back().copied().unwrap_or(0.0);
    let prefill_now = app.metrics.prefill.back().copied().unwrap_or(0.0);

    let chart = canvas(ThroughputChart {
        decode: app.metrics.decode.iter().copied().collect(),
        prefill: app.metrics.prefill.iter().copied().collect(),
        live: ready,
        decode_label: lang.decode_label(),
        prefill_label: lang.prefill_label(),
    })
    .width(Length::Fill)
    .height(Length::Fixed(176.0));

    let head = row![
        column![
            text(lang.telemetry())
                .size(9.5)
                .font(crate::fonts::mono())
                .color(theme::SOFT),
            text(lang.runtime_metrics())
                .size(16.0)
                .font(crate::fonts::semibold())
                .color(theme::TEXT),
        ]
        .spacing(1),
        Space::new().width(Length::Fill),
        text(lang.last_60()).size(11.0).color(theme::SOFT),
    ]
    .align_y(Alignment::Start);

    let legend = row![
        legend_item(
            theme::ACCENT,
            lang.decode_label(),
            format!("{decode_now:.1}"),
            lang.tok_s(),
            ready
        ),
        legend_item(
            theme::BLUE,
            lang.prefill_label(),
            format!("{prefill_now:.0}"),
            lang.tok_s(),
            ready
        ),
        Space::new().width(Length::Fill),
        text(lang.chart_hint()).size(10.0).color(theme::SOFT),
    ]
    .spacing(16)
    .align_y(Alignment::Center);

    let stats = session_stats(app);

    container(
        column![
            head,
            legend,
            chart,
            row![
                text("−60 s")
                    .size(10.0)
                    .font(crate::fonts::mono())
                    .color(theme::SOFT),
                Space::new().width(Length::Fill),
                text(lang.chart_hint())
                    .size(10.0)
                    .font(crate::fonts::mono())
                    .color(theme::SOFT),
                Space::new().width(Length::Fill),
                text(lang.now())
                    .size(10.0)
                    .font(crate::fonts::mono())
                    .color(theme::SOFT),
            ],
            divider(),
            stats,
        ]
        .spacing(9),
    )
    .style(theme::panel)
    .padding(16)
    .width(Length::FillPortion(3))
    .height(Length::Fill)
    .into()
}

fn legend_item<'a>(
    color: iced::Color,
    label: &'a str,
    value: String,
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
        text(if ready { value } else { "—".to_owned() })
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
    let ready = app.phase.is_ready() && app.metrics.ram_total > 0.0;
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
        stat(
            lang.stat_total(),
            if ready {
                fmt_int(metrics.total_tokens())
            } else {
                dash.clone()
            },
            None
        ),
        stat(
            lang.stat_input(),
            if ready {
                fmt_int(metrics.input_tokens)
            } else {
                dash.clone()
            },
            None
        ),
        stat(
            lang.stat_output(),
            if ready {
                fmt_int(metrics.output_tokens)
            } else {
                dash.clone()
            },
            None
        ),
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
    .into()
}

fn memory_card(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let service_ready = app.phase.is_ready();
    let has_local = app.metrics.ram_total > 0.0;
    let metrics = &app.metrics;

    let ram_pct = (metrics.ram_used / metrics.ram_total.max(0.1) * 100.0).round();
    let vram_pct = (metrics.vram_used / metrics.vram_total.max(0.1) * 100.0).round();

    let ram = memory_row(
        lang.ram_label(),
        lang.whole_machine(),
        metrics.ram_used,
        metrics.ram_total,
        ram_pct,
        theme::BLUE,
        metrics.ram_total > 0.0,
        lang.used_suffix(),
        lang.total_capacity(),
    );

    let vram = memory_row(
        lang.vram_label(),
        &metrics.gpu,
        metrics.vram_used,
        metrics.vram_total,
        vram_pct,
        theme::ACCENT,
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
            text(if service_ready {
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
            values: metrics.pcie_history.iter().copied().collect(),
            color: theme::BLUE,
        })
        .width(Length::Fill)
        .height(Length::Fixed(26.0)),
        text(if service_ready {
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
            row![
                column![
                    text(lang.telemetry())
                        .size(9.5)
                        .font(crate::fonts::mono())
                        .color(theme::SOFT),
                    text(lang.memory_bus())
                        .size(16.0)
                        .font(crate::fonts::semibold())
                        .color(theme::TEXT),
                ]
                .spacing(1),
                Space::new().width(Length::Fill),
                {
                    let stale = service_ready && metrics.sample_age_secs > 4;
                    badge(
                        if !has_local {
                            lang.label_unknown()
                        } else if !service_ready {
                            lang.label_local_hardware()
                        } else if stale {
                            lang.label_stale()
                        } else {
                            lang.label_idle()
                        },
                        if stale { Tone::Warning } else { Tone::Neutral },
                    )
                },
            ]
            .align_y(Alignment::Start),
            Space::new().height(Length::Fixed(4.0)),
            ram,
            divider(),
            vram,
            divider(),
            pcie,
            Space::new().height(Length::Fill),
            text(if service_ready {
                lang.sample_hz()
            } else {
                lang.sample_hz_local()
            })
            .size(10.0)
            .font(crate::fonts::mono())
            .color(theme::SOFT),
        ]
        .spacing(7),
    )
    .style(theme::panel)
    .padding(16)
    .width(Length::FillPortion(2))
    .height(Length::Fill)
    .into()
}

#[allow(clippy::too_many_arguments)]
fn memory_row<'a>(
    label: &'a str,
    detail: &'a str,
    used: f32,
    total: f32,
    pct: f32,
    color: iced::Color,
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
            .girth(Length::Fixed(5.0))
            .style(theme::bar(color)),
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
