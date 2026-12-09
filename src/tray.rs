//! 系统托盘：独立线程创建 tray-icon 并泵 Windows 消息，菜单事件回传给 UI。

use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::mpsc::channel;
use std::time::Duration;

use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

const TOOLTIP: &str = "Strata · 本地推理控制台";

#[derive(Debug, Clone, Copy)]
pub enum Action {
    Show,
    ToggleService,
    CopyUrl,
    Quit,
}

static EVENTS: OnceLock<Mutex<Vec<Action>>> = OnceLock::new();
static READY: Mutex<bool> = Mutex::new(false);

fn events() -> &'static Mutex<Vec<Action>> {
    EVENTS.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn start() -> bool {
    let Ok(mut ready) = READY.lock() else {
        return false;
    };
    if *ready {
        return true;
    }

    let (ready_tx, ready_rx) = channel::<bool>();
    let thread = std::thread::Builder::new()
        .name("strata-tray".to_owned())
        .spawn(move || {
            let menu = Menu::new();
            let show = MenuItem::with_id("show", "显示 Strata", true, None);
            let toggle = MenuItem::with_id("toggle", "启动 / 暂停服务", true, None);
            let copy = MenuItem::with_id("copy", "复制 Base URL", true, None);
            let quit = MenuItem::with_id("quit", "退出", true, None);
            let separator = PredefinedMenuItem::separator();

            if let Err(error) = menu.append_items(&[&show, &toggle, &copy, &separator, &quit]) {
                let _ = ready_tx.send(false);
                eprintln!("tray menu: {error}");
                return;
            }

            let icon = match make_icon() {
                Ok(icon) => icon,
                Err(error) => {
                    let _ = ready_tx.send(false);
                    eprintln!("tray icon: {error}");
                    return;
                }
            };

            let tray = match TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_icon(icon)
                .with_tooltip(TOOLTIP)
                .with_menu_on_left_click(false)
                .build()
            {
                Ok(tray) => tray,
                Err(error) => {
                    let _ = ready_tx.send(false);
                    eprintln!("tray build: {error}");
                    return;
                }
            };

            // Windows 上 build() 成功只代表建好了托盘窗口。用实际的 Shell
            // 更新结果确认图标已注册；溢出区里的图标也能通过此检查。
            if let Err(error) = tray.set_tooltip(Some(TOOLTIP)) {
                let _ = ready_tx.send(false);
                eprintln!("tray registration: {error}");
                return;
            }

            if ready_tx.send(true).is_err() {
                return;
            }

            if promote_icon() {
                let _ = tray.set_visible(false);
                let _ = tray.set_visible(true);
            }

            loop {
                pump_messages();

                while let Ok(event) = TrayIconEvent::receiver().try_recv() {
                    if matches!(
                        event,
                        TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        }
                    ) {
                        if let Ok(mut events) = events().lock() {
                            events.push(Action::Show);
                        }
                    }
                }

                while let Ok(event) = MenuEvent::receiver().try_recv() {
                    let id = event.id.as_ref();
                    let action = match id {
                        "show" => Some(Action::Show),
                        "toggle" => Some(Action::ToggleService),
                        "copy" => Some(Action::CopyUrl),
                        "quit" => Some(Action::Quit),
                        _ => None,
                    };
                    if let Some(action) = action {
                        if let Ok(mut events) = events().lock() {
                            events.push(action);
                        }
                    }
                }

                std::thread::sleep(Duration::from_millis(30));
            }
        });

    *ready = thread.is_ok()
        && ready_rx
            .recv_timeout(Duration::from_secs(3))
            .unwrap_or(false);
    *ready
}

pub fn drain() -> Vec<Action> {
    events()
        .lock()
        .map(|mut events| std::mem::take(&mut *events))
        .unwrap_or_default()
}

/// 菜单点击是低频事件：只在真的有动作时产出消息，空闲时不再周期性唤醒界面。
pub fn subscription() -> iced::Subscription<Action> {
    use iced::futures::sink::SinkExt;

    iced::Subscription::run(|| {
        iced::stream::channel(16, async |mut output| {
            loop {
                for action in drain() {
                    if output.send(action).await.is_err() {
                        return;
                    }
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        })
    })
}

fn make_icon() -> Result<Icon, String> {
    const SIZE: u32 = 32;
    Icon::from_rgba(crate::icons::mark_rgba(SIZE), SIZE, SIZE).map_err(|error| error.to_string())
}

/// 让 Windows 11 把托盘图标放进任务栏托盘区，而不是默认的 ^ 溢出区。
///
/// 系统把用户选择保存在 `HKCU\Control Panel\NotifyIconSettings`。这里只补
/// `IsPromoted` 缺省的情况，用户主动收起（0）时保持不动。资源管理器刚注册
/// 图标时键值可能还没写出来，所以稍等重试几次。
#[cfg(windows)]
fn promote_icon() -> bool {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};

    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let exe = exe.to_string_lossy().to_lowercase();
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok(root) =
        hkcu.open_subkey_with_flags(r"Control Panel\NotifyIconSettings", KEY_READ | KEY_WRITE)
    else {
        return false;
    };

    let mut changed = false;
    for _ in 0..10 {
        let mut found = false;
        for name in root.enum_keys().flatten() {
            let Ok(key) = root.open_subkey_with_flags(&name, KEY_READ | KEY_WRITE) else {
                continue;
            };
            let Ok(path) = key.get_value::<String, _>("ExecutablePath") else {
                continue;
            };
            if path.to_lowercase() != exe {
                continue;
            }
            found = true;
            if key.get_value::<u32, _>("IsPromoted").is_err() {
                if key.set_value("IsPromoted", &1u32).is_ok() {
                    changed = true;
                }
            }
        }
        if changed {
            return true;
        }
        if found {
            // 已经有明确的用户选择，尊重它。
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}

#[cfg(not(windows))]
fn promote_icon() -> bool {
    false
}

fn pump_messages() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
        };
        let mut message: MSG = std::mem::zeroed();
        while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}
