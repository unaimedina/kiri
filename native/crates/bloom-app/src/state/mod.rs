//! App-wide GPUI state: [`Settings`], [`Theme`], [`Locale`] globals and the bus [`EventHub`].
//!
//! `state::init(cx)` installs the globals; `state::dispatch(cx, &event)` (called by the bus
//! pump in `app`) keeps them in sync with platform events and then fans the event out to
//! handlers registered with [`on_event`]. Views react with `cx.observe_global::<T>(..)`.
pub mod settings;
pub mod theme;

use std::rc::Rc;

use gpui::{App, BorrowAppContext, Global};

pub use settings::Settings;
pub use theme::{Palette, Theme};

use crate::i18n;
use crate::platform::bus::Event;

/// GPUI global: the active UI locale code (one of `i18n::LOCALES`). Observe it to re-render
/// localized text on language changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Locale {
    pub code: &'static str,
}

impl Global for Locale {}

impl Locale {
    pub fn global(cx: &App) -> Self {
        *cx.global::<Self>()
    }
}

type Handler = Rc<dyn Fn(&Event, &mut App)>;

/// GPUI global: subscribers to platform bus events (on the UI thread).
#[derive(Default)]
pub struct EventHub {
    handlers: Vec<Handler>,
}

impl Global for EventHub {}

/// Registers a handler for every bus event (after the globals were updated).
pub fn on_event(cx: &mut App, f: impl Fn(&Event, &mut App) + 'static) {
    cx.default_global::<EventHub>().handlers.push(Rc::new(f));
}

/// Installs the globals from `platform::settings` (call after `settings::init`).
pub fn init(cx: &mut App) {
    let settings = Settings::load();
    let code = i18n::apply_language_setting(Some(settings.language()));
    let accent = theme::system_accent();
    cx.set_global(Theme::from_settings(&settings, accent));
    cx.set_global(settings);
    cx.set_global(Locale { code });
    cx.default_global::<EventHub>();
}

/// Applies a bus event to the globals, then notifies [`on_event`] handlers.
pub fn dispatch(cx: &mut App, event: &Event) {
    match event {
        Event::SettingChanged { key, value, .. } => {
            let changed = cx.update_global::<Settings, _>(|s, _| s.apply(key, value.as_deref()));
            if changed {
                if Theme::is_theme_key(key) {
                    Theme::refresh(cx);
                }
                if key == "bloom-language" {
                    let code = i18n::apply_language_setting(value.as_deref());
                    cx.set_global(Locale { code });
                    cx.refresh_windows();
                }
            }
        }
        Event::SystemAccentChanged(hex) => Theme::set_accent(cx, hex.clone()),
        _ => {}
    }
    let handlers = cx
        .try_global::<EventHub>()
        .map(|h| h.handlers.clone())
        .unwrap_or_default();
    for h in handlers {
        h(event, cx);
    }
}
