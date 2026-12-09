//! 系统托盘：独立线程创建 tray-icon 并泵 Windows 消息，菜单事件回传给 UI。

use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIconBuilder};

#[derive(Debug, Clone, Copy)]
pub enum Action {
    Show,
    ToggleService,
    CopyUrl,
    Quit,
}

enum Control {
    Stop,
}

static EVENTS: OnceLock<Mutex<Vec<Action>>> = OnceLock::new();
static CONTROL: OnceLock<Mutex<Option<Sender<Control>>>> = OnceLock::new();
static RUNNING: AtomicBool = AtomicBool::new(false);

fn events() -> &'static Mutex<Vec<Action>> {
    EVENTS.get_or_init(|| Mutex::new(Vec::new()))
}

fn control() -> &'static Mutex<Option<Sender<Control>>> {
    CONTROL.get_or_init(|| Mutex::new(None))
}

pub fn start() -> bool {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return true;
    }

    let (control_tx, control_rx) = channel::<Control>();
    if let Ok(mut slot) = control().lock() {
        *slot = Some(control_tx);
    }

    let (ready_tx, ready_rx) = channel::<bool>();
    std::thread::Builder::new()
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
                RUNNING.store(false, Ordering::SeqCst);
                eprintln!("tray menu: {error}");
                return;
            }

            let icon = match make_icon() {
                Ok(icon) => icon,
                Err(error) => {
                    let _ = ready_tx.send(false);
                    RUNNING.store(false, Ordering::SeqCst);
                    eprintln!("tray icon: {error}");
                    return;
                }
            };

            let _tray = match TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_icon(icon)
                .with_tooltip("Strata · 本地推理控制台")
                .build()
            {
                Ok(tray) => tray,
                Err(error) => {
                    let _ = ready_tx.send(false);
                    RUNNING.store(false, Ordering::SeqCst);
                    eprintln!("tray build: {error}");
                    return;
                }
            };

            let _ = ready_tx.send(true);

            loop {
                pump_messages();

                match control_rx.try_recv() {
                    Ok(Control::Stop) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                    _ => {}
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

            RUNNING.store(false, Ordering::SeqCst);
        })
        .ok();

    ready_rx
        .recv_timeout(Duration::from_secs(3))
        .unwrap_or(false)
}

pub fn stop() {
    if let Ok(mut slot) = control().lock() {
        if let Some(sender) = slot.take() {
            let _ = sender.send(Control::Stop);
        }
    }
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
    let mut rgba = vec![0u8; (SIZE * SIZE * 4) as usize];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = (x as i32 - 16).abs();
            let dy = (y as i32 - 16).abs();
            let inside = dx * 3 + dy * 4 <= 42;
            let edge = (dx * 3 + dy * 4) > 34;
            let index = ((y * SIZE + x) * 4) as usize;
            if inside {
                let (r, g, b) = if edge {
                    (0x6F, 0xB9, 0x8F)
                } else {
                    (0x94, 0xE8, 0xBB)
                };
                rgba[index] = r;
                rgba[index + 1] = g;
                rgba[index + 2] = b;
                rgba[index + 3] = 255;
            }
        }
    }
    Icon::from_rgba(rgba, SIZE, SIZE).map_err(|error| error.to_string())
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
