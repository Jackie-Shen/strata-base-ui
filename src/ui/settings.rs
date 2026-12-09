//! 设置：目录、桌面集成、更新与维护、高级配置。所有开关即时生效。

use iced::widget::{Space, checkbox, column, container, row, text, text_input};
use iced::{Alignment, Element, Length};

use crate::app::{App, Message, PathTarget};
use crate::i18n::Locale;
use crate::model::{Page, Tone};
use crate::theme;
use crate::ui::components::{self, badge, divider, small};

pub fn view(app: &App) -> Element<'_, Message> {
    column![
        directories(app),
        desktop(app),
        maintenance(app),
        advanced(app),
    ]
    .spacing(12)
    .width(Length::Fill)
    .into()
}

fn panel_head(title: &str) -> Element<'_, Message> {
    text(title)
        .size(17.0)
        .font(crate::fonts::semibold())
        .color(theme::TEXT)
        .width(Length::Fill)
        .into()
}

fn directories(app: &App) -> Element<'_, Message> {
    let lang = app.lang();

    let model = components::field(
        lang.model_directory(),
        components::directory_control(
            &lang,
            r"cli\models",
            &app.settings.model_dir,
            Message::ModelDir,
            PathTarget::ModelDir,
            Some(Message::RestoreModelDir),
        ),
    );

    let engine = components::field(
        lang.engine_directory(),
        components::directory_control(
            &lang,
            r"cli\components",
            &app.settings.engine_dir,
            Message::EngineDir,
            PathTarget::EngineDir,
            Some(Message::RestoreEngineDir),
        ),
    );

    container(
        column![
            row![
                panel_head(lang.dirs_title()),
                small(lang.check_space(), Message::CheckSpace),
            ]
            .align_y(Alignment::Center),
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
            panel_head(lang.desktop_startup()),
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

    let auto = column![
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
    .spacing(8);

    container(
        column![
            row![
                panel_head(lang.updates_title()),
                badge(lang.independent_channel(), Tone::Neutral),
            ]
            .align_y(Alignment::Start),
            divider(),
            maintenance_row(
                cli_title,
                lang.cli_hint(),
                row![
                    components::small_maybe(
                        if app.checking_updates {
                            lang.checking_updates()
                        } else {
                            lang.action_check_update()
                        },
                        (!app.engine_busy && !app.checking_updates)
                            .then_some(Message::CheckUpdates),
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
                app_title,
                lang.desktop_hint(),
                small(
                    lang.action_check_app(),
                    Message::HistoryAction("app-update".into())
                ),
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
        text_input(
            "https://github.com/Niko1221/Strata/releases",
            &app.settings.update_source,
        )
        .on_input(Message::UpdateSource)
        .padding(7)
        .size(12.0)
        .font(crate::fonts::mono())
        .style(theme::input),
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

    let download_source = column![
        text(lang.download_source())
            .size(12.5)
            .font(crate::fonts::semibold())
            .color(theme::TEXT),
        row![
            choice(
                lang.source_auto(),
                app.settings.download_source_choice() == "auto",
                Message::SetDownloadSource("auto".into()),
            ),
            choice(
                lang.source_huggingface(),
                app.settings.download_source_choice() == "huggingface",
                Message::SetDownloadSource("huggingface".into()),
            ),
            choice(
                lang.source_modelscope(),
                app.settings.download_source_choice() == "modelscope",
                Message::SetDownloadSource("modelscope".into()),
            ),
        ]
        .spacing(7),
    ]
    .spacing(6);

    container(
        column![
            panel_head(lang.advanced_title()),
            divider(),
            source,
            text(lang.update_source_hint())
                .size(11.0)
                .color(theme::SOFT),
            divider(),
            download_source,
            text(lang.download_source_hint())
                .size(11.0)
                .color(theme::SOFT),
            divider(),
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
