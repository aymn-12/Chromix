//! Windows System Tray integration so lighting continues at 0% GPU when the
//! user closes the main window while gaming or working.

use std::sync::Arc;

use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

const MENU_OPEN_ID: &str = "chromix_tray_open";
const MENU_QUIT_ID: &str = "chromix_tray_quit";

pub struct AppTray {
    _tray: TrayIcon,
}

fn load_tray_icon() -> Option<Icon> {
    #[cfg(target_os = "windows")]
    if let Ok(icon) = Icon::from_resource(1, Some((32, 32))) {
        return Some(icon);
    }

    // Fallback 16x16 Tri-Aperture terracotta/emerald/violet ring if Win32 resource
    // ID 1 is unavailable (for example in stripped/non-Windows test builds).
    let size = 16usize;
    let mut rgba = vec![0u8; size * size * 4];
    let center = 7.5f32;
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let dist = (dx * dx + dy * dy).sqrt();
            if (3.2..=7.2).contains(&dist) {
                let angle = dy.atan2(dx).to_degrees().rem_euclid(360.0);
                let (r, g, b) = if angle < 120.0 {
                    (217u8, 119u8, 87u8)
                } else if angle < 240.0 {
                    (52u8, 211u8, 153u8)
                } else {
                    (156u8, 135u8, 245u8)
                };
                let idx = (y * size + x) * 4;
                rgba[idx] = r;
                rgba[idx + 1] = g;
                rgba[idx + 2] = b;
                rgba[idx + 3] = 255;
            }
        }
    }
    Icon::from_rgba(rgba, size as u32, size as u32).ok()
}

pub fn init_tray<FOpen, FQuit>(on_open: FOpen, on_quit: FQuit) -> anyhow::Result<AppTray>
where
    FOpen: Fn() + Send + Sync + 'static,
    FQuit: Fn() + Send + Sync + 'static,
{
    let on_open = Arc::new(on_open);
    let menu = Menu::new();
    let open_item = MenuItem::with_id(MENU_OPEN_ID, "Open Chromix", true, None);
    let sep = PredefinedMenuItem::separator();
    let quit_item = MenuItem::with_id(MENU_QUIT_ID, "Quit Chromix", true, None);
    menu.append_items(&[&open_item, &sep, &quit_item])?;

    let mut builder = TrayIconBuilder::new()
        .with_tooltip("Chromix - RGB Controller (running in background)")
        .with_menu(Box::new(menu));

    if let Some(icon) = load_tray_icon() {
        builder = builder.with_icon(icon);
    }

    let tray = builder.build()?;

    let open_on_click = Arc::clone(&on_open);
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if matches!(
            event,
            TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            } | TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
        ) {
            open_on_click();
        }
    }));

    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        if event.id.0 == MENU_OPEN_ID {
            on_open();
        } else if event.id.0 == MENU_QUIT_ID {
            on_quit();
        }
    })));

    Ok(AppTray { _tray: tray })
}
