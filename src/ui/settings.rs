//! 设置：目录、桌面集成、更新与维护、高级配置。所有开关即时生效。

use iced::widget::{Space, checkbox, column, container, row, text, text_input};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Message, PathTarget};
use crate::i18n::Locale;
use crate::model::{Page, Tone};
use crate::theme;
use crate::ui::components::{self, badge, divider, small};

pub fn view(app: &App) -> Element<'_, Message> {
    column![
        page_head(app),
        directories(app),
        Space::new().height(Length::Fixed(12.0)),
        desktop(app),
        Space::new().height(Length::Fixed(12.0)),
        maintenance(app),
        Space::new().height(Length::Fixed(12.0)),
        advanced(app),
    ]
    .width(Length::Fill)
    .into()
}

fn page_head(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    row![
        column![
            text(lang.settings_eyebrow())
                .size(9.5)
                .font(crate::fonts::mono())
                .color(theme::SOFT),
            text(lang.settings_title())
                .size(27.0)
                .font(crate::fonts::semibold())
                .color(theme::TEXT),
            text(lang.settings_desc()).size(11.5).color(theme::MUTED),
        ]
        .spacing(2),
        row![
            crate::ui::locale_toggle(app),
            small(lang.restore_defaults(), Message::RestoreDefaults),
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

fn panel_head<'a>(eyebrow: &'a str, title: &'a str) -> Element<'a, Message> {
    column![
        text(eyebrow)
            .size(9.5)
            .font(crate::fonts::mono())
            .color(theme::SOFT),
        text(title)
            .size(17.0)
            .font(crate::fonts::semibold())
            .color(theme::TEXT),
    ]
    .spacing(2)
    .into()
}

fn directories(app: &App) -> Element<'_, Message> {
    let lang = app.lang();

    let model = components::field(
        lang.model_directory(),
        row![
            text_input("D:\\Models\\Strata", &app.settings.model_dir)
                .on_input(Message::ModelDir)
                .padding(7)
                .size(12.0)
                .font(crate::fonts::mono())
                .style(theme::input)
                .width(Length::Fill),
            small(
                lang.action_choose_dir(),
                Message::PickPath(PathTarget::ModelDir)
            ),
        ]
        .spacing(7),
    );

    let engine = components::field(
        lang.engine_directory(),
        row![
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
        .spacing(7),
    );

    container(
        column![
            row![
                panel_head("DIRECTORIES", lang.dirs_title()),
                Space::new().width(Length::Fill),
                small(lang.check_space(), Message::CheckSpace),
            ]
            .align_y(Alignment::Start),
            divider(),
            model,
            engine,
            text(lang.dirs_hint()).size(11.0).color(theme::SOFT),
        ]
        .spacing(11),
    )
    .style(theme::panel)
    .padding(18)
    .width(Length::Fill)
    .into()
}

fn desktop(app: &App) -> Element<'_, Message> {
    let lang = app.lang();

    let tray = toggle_row(
        lang.enable_tray(),
        lang.default_on(),
        app.settings.tray,
        Message::ToggleTray,
    );

    let autostart = toggle_row(
        lang.autostart(),
        lang.autostart_hint(),
        app.settings.autostart,
        Message::ToggleAutostart,
    );

    let close = column![
        text(lang.close_behavior())
            .size(12.5)
            .font(crate::fonts::semibold())
            .color(theme::TEXT),
        row![
            choice(
                lang.close_to_tray(),
                app.settings.close_to_tray,
                Message::SetCloseToTray(true),
            ),
            choice(
                lang.close_exit(),
                !app.settings.close_to_tray,
                Message::SetCloseToTray(false),
            ),
        ]
        .spacing(7),
    ]
    .spacing(6);

    let language = column![
        text(lang.language())
            .size(12.5)
            .font(crate::fonts::semibold())
            .color(theme::TEXT),
        row![
            choice(
                "简体中文",
                app.locale == Locale::Zh,
                Message::SetLocale(Locale::Zh),
            ),
            choice(
                "English",
                app.locale == Locale::En,
                Message::SetLocale(Locale::En),
            ),
        ]
        .spacing(7),
    ]
    .spacing(6);

    container(
        column![
            panel_head("WINDOWS INTEGRATION", lang.desktop_startup()),
            divider(),
            tray,
            divider(),
            autostart,
            divider(),
            row![close.width(Length::Fill), language.width(Length::Fill)]
                .spacing(24)
                .align_y(Alignment::Start),
        ]
        .spacing(11),
    )
    .style(theme::panel)
    .padding(18)
    .width(Length::Fill)
    .into()
}

fn maintenance(app: &App) -> Element<'_, Message> {
    let lang = app.lang();
    let cli_title = lang
        .cli_runtime()
        .replace("0.2.29", &app.cli_short_version());
    let app_title = lang
        .desktop_manager()
        .replace("0.4.0", env!("CARGO_PKG_VERSION"));

    let auto = row![
        checkbox(app.settings.auto_update)
            .label(lang.auto_update())
            .on_toggle(Message::SetAutoUpdate)
            .size(15.0)
            .style(theme::checkbox_style),
        checkbox(app.settings.auto_delete_old)
            .label(lang.auto_delete_old())
            .on_toggle(Message::SetAutoDeleteOld)
            .size(15.0)
            .style(theme::checkbox_style),
    ]
    .spacing(18)
    .align_y(Alignment::Center);

    container(
        column![
            row![
                panel_head("MAINTENANCE", lang.updates_title()),
                Space::new().width(Length::Fill),
                badge(lang.independent_channel(), Tone::Neutral),
            ]
            .align_y(Alignment::Start),
            divider(),
            maintenance_row(
                cli_title.clone(),
                lang.cli_hint(),
                row![
                    small(
                        lang.action_check_update(),
                        Message::HistoryAction("cli-update".into())
                    ),
                    small(
                        lang.action_history(),
                        Message::HistoryAction("cli-history".into())
                    ),
                ]
                .spacing(6),
            ),
            divider(),
            maintenance_row(
                lang.config_file(),
                lang.config_hint(),
                row![
                    small(
                        lang.action_check_update(),
                        Message::HistoryAction("config-update".into())
                    ),
                    small(
                        lang.action_history(),
                        Message::HistoryAction("config-history".into())
                    ),
                ]
                .spacing(6),
            ),
            divider(),
            maintenance_row(
                app_title.clone(),
                lang.desktop_hint(),
                small(
                    lang.action_check_app(),
                    Message::HistoryAction("app-update".into())
                ),
            ),
            divider(),
            maintenance_row(
                lang.setup_wizard(),
                lang.setup_hint(),
                small(lang.open_wizard(), Message::Navigate(Page::Setup)),
            ),
            divider(),
            maintenance_row(lang.auto_update_clean(), lang.auto_update_hint(), auto),
        ]
        .spacing(11),
    )
    .style(theme::panel)
    .padding(18)
    .width(Length::Fill)
    .into()
}

fn advanced(app: &App) -> Element<'_, Message> {
    let lang = app.lang();

    let source = components::field(
        lang.update_source(),
        container(
            text(&app.settings.update_source)
                .size(12.0)
                .font(crate::fonts::mono())
                .color(theme::MUTED),
        )
        .style(theme::readout)
        .padding(Padding::from([7.0, 9.0]))
        .width(Length::Fill),
    );

    let proxy = components::field(
        lang.proxy(),
        text_input("http://127.0.0.1:7890", &app.settings.proxy)
            .on_input(Message::Proxy)
            .padding(7)
            .size(12.0)
            .font(crate::fonts::mono())
            .style(theme::input),
    );

    container(
        column![
            panel_head("ADVANCED", lang.advanced_title()),
            divider(),
            source,
            text(lang.update_source_hint())
                .size(11.0)
                .color(theme::SOFT),
            proxy,
            row![
                Space::new().width(Length::Fill),
                small(lang.nav_logs(), Message::Navigate(Page::Logs)),
            ],
        ]
        .spacing(11),
    )
    .style(theme::panel)
    .padding(18)
    .width(Length::Fill)
    .into()
}

fn toggle_row<'a>(
    title: &'a str,
    hint: &'a str,
    value: bool,
    message: impl Fn(bool) -> Message + 'a,
) -> Element<'a, Message> {
    row![
        column![
            text(title)
                .size(12.5)
                .font(crate::fonts::semibold())
                .color(theme::TEXT),
            text(hint).size(11.0).color(theme::SOFT),
        ]
        .spacing(2)
        .width(Length::Fill),
        checkbox(value)
            .on_toggle(message)
            .size(15.0)
            .style(theme::checkbox_style),
    ]
    .align_y(Alignment::Center)
    .into()
}

fn choice<'a>(label: &'a str, selected: bool, message: Message) -> Element<'a, Message> {
    if selected {
        components::primary(label, message)
    } else {
        components::secondary(label, message)
    }
}

fn maintenance_row<'a>(
    title: impl Into<String>,
    hint: &'a str,
    actions: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    row![
        column![
            text(title.into())
                .size(12.5)
                .font(crate::fonts::semibold())
                .color(theme::TEXT),
            text(hint).size(11.0).color(theme::SOFT),
        ]
        .spacing(2)
        .width(Length::Fill),
        actions.into(),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .into()
}
