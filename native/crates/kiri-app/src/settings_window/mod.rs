//! The Settings window: a normal, resizable, taskbar-visible window with a Mica backdrop.
//!
//! Rune port status: **stub**. [`open`] opens the real window (`win::Surface::panel`,
//! `Role::Settings`, centred on the active monitor at 800×600 × `kiri-scale`, single
//! instance) with only its title drawn. Port the tabs from `legacy-gpui/src/settings_window/`
//! (mod.rs, rows.rs, widgets.rs, preview.rs, tab_*.rs). Already here: [`city`], [`dialogs`]
//! (callback-based), [`model`], [`search`].
pub mod city;
pub mod dialogs;
pub mod model;
pub mod search;

use rune::{col, text, Cx, El, Tx};

use crate::platform::{self, bus::Event, windows::Role};
use crate::state::theme::ColorExt;
use crate::state::{Settings, Shell};
use crate::t;
use crate::ui::kiri;
use crate::win::{self, Surface};

/// The settings window's key.
pub const KEY: &str = "settings";

/// Logical size before `kiri-scale` (Settings.tsx `resize_settings_window`).
const BASE_W: f32 = 800.;
const BASE_H: f32 = 600.;
/// Smallest logical size.
const MIN_W: f32 = 600.;
const MIN_H: f32 = 420.;

/// `Shell::settings_win`.
#[derive(Default)]
pub struct SettingsWindowState {
    /// The last failed write (`useSettings` `saveError`), shown as a banner.
    pub save_error: Option<String>,
}

/// Nothing to start yet (the window opens on `Event::OpenSettings`). Once, at startup.
pub fn init(_: &mut Shell, _: &mut Tx) {}

/// Bus events.
pub fn on_event(s: &mut Shell, ev: &Event, tx: &mut Tx) {
    match ev {
        Event::OpenSettings => open(s, tx),
        Event::SettingChanged { .. } | Event::SystemAccentChanged(_) => {
            win::set_panel_dark(KEY, !s.theme.palette.is_light);
        }
        _ => {}
    }
}

/// Persists a setting; a failure is recorded for the save-error banner.
pub fn set(s: &mut Shell, key: &str, value: Option<&str>) {
    if let Err(e) = Settings::set(key, value) {
        report_save_error(s, e);
    }
}

/// Records a failed write for the save-error banner.
pub fn report_save_error(s: &mut Shell, e: String) {
    eprintln!("kiri: settings save failed: {e}");
    s.settings_win.save_error = Some(e);
}

/// Opens the settings window centred on the active monitor, or focuses the open one.
pub fn open(s: &mut Shell, _: &mut Tx) {
    if win::focus(KEY) {
        return;
    }
    let Some(m) = platform::monitor::active_monitor() else {
        eprintln!("kiri: no monitor for Settings");
        return;
    };
    let scale = s.settings.scale();
    let rect = win::center(&m, BASE_W * scale, BASE_H * scale);
    Surface::panel(KEY, rect, view)
        .role(Role::Settings)
        .title(t!("settings.title"))
        .min_size((MIN_W, MIN_H))
        .on_ready(on_ready)
        .open();
}

fn on_ready(s: &mut Shell, _: &mut Tx) {
    win::set_panel_dark(KEY, !s.theme.palette.is_light);
    win::focus(KEY);
}

/// The settings window's view.
pub fn view(s: &Shell, _: &mut Cx<Shell>) -> El {
    let p = s.palette();
    col().w_full().padding(24.).child(
        text(t!("settings.title"))
            .font(kiri::HEADER)
            .color(p.text.color()),
    )
}

/// Opens a URL or protocol link with the shell (GitHub profile, `codex://settings`).
pub fn open_url(url: &str) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = |s: &str| {
        s.encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>()
    };
    let (verb, file) = (wide("open"), wide(url));
    let r = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if r.0 as usize <= 32 {
        Err(t!("settings.couldNotOpen", url = url))
    } else {
        Ok(())
    }
}
