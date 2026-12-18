//! The Command Center (`command-center` panel of src/App.tsx): network, dock-mode,
//! Bluetooth and notch-mode tiles, the circular action row and the volume and brightness
//! sliders, styled as in App.css (`.cc-*` and "Liquid Glass controls").
pub mod levels;
pub mod track;

use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, px, relative, rems, App, Context, Entity, FontWeight, Hsla, MouseButton,
    SharedString, Task, Window,
};

use self::levels::Levels;
use self::track::DragState;
use super::PanelId;
use crate::notch::may_write_settings;
use crate::platform::{self, bus::Event, types::WifiStatus};
use crate::state::settings::EdgeMode;
use crate::state::theme::{ColorExt, Palette};
use crate::state::{self, Settings, Theme};
use crate::t;
use crate::ui::glass::{self, GlassState};
use crate::ui::sf_icons::{SfIcon, SfIconName};
use crate::ui::{Icon, IconName};

/// Registers the panel (called once the notch exists).
pub fn register(cx: &mut App) {
    let view = cx.new(CommandCenter::new);
    super::register_panel(cx, PanelId::CommandCenter, view, None);
}

/// The next mode of a tile cycling fixed → smart → peek.
pub fn next_mode(m: EdgeMode) -> EdgeMode {
    match m {
        EdgeMode::Fixed => EdgeMode::Smart,
        EdgeMode::Smart => EdgeMode::Peek,
        EdgeMode::Peek => EdgeMode::Fixed,
    }
}

fn mode_value(m: EdgeMode) -> &'static str {
    match m {
        EdgeMode::Fixed => "fixed",
        EdgeMode::Smart => "smart",
        EdgeMode::Peek => "peek",
    }
}

fn mode_label(m: EdgeMode) -> String {
    t!(match m {
        EdgeMode::Fixed => "common.behavior.fixed",
        EdgeMode::Smart => "common.behavior.smart",
        EdgeMode::Peek => "common.behavior.peek",
    })
}

/// `CommandVolumeIcon`.
pub fn volume_icon(level: f32) -> IconName {
    if level <= 0. {
        IconName::VolumeX
    } else if level < 0.33 {
        IconName::Volume
    } else if level < 0.67 {
        IconName::Volume1
    } else {
        IconName::Volume2
    }
}

/// `CommandBrightnessIcon`.
pub fn brightness_icon(level: u32) -> IconName {
    if level < 34 {
        IconName::SunDim
    } else if level < 67 {
        IconName::SunMedium
    } else {
        IconName::Sun
    }
}

/// The status line of the Wi-Fi tile.
pub fn wifi_status_text(status: Option<&WifiStatus>) -> String {
    match status {
        None => "…".into(),
        Some(s) if !s.enabled => t!("notch.commandCenter.off"),
        Some(s) if s.connected => s
            .ssid
            .clone()
            .unwrap_or_else(|| t!("notch.commandCenter.connected")),
        Some(_) => t!("notch.commandCenter.notConnected"),
    }
}

/// The status line of the Bluetooth tile.
pub fn bluetooth_status_text(enabled: bool, names: &[String]) -> String {
    if !enabled {
        return t!("notch.commandCenter.off");
    }
    match names {
        [] => t!("notch.commandCenter.on"),
        [one] => one.clone(),
        many => crate::i18n::t_count("ui.app.connectedCount", many.len() as i64, &[]),
    }
}

pub struct CommandCenter {
    wifi: Option<WifiStatus>,
    bluetooth: bool,
    bt_names: Vec<String>,
    saver: bool,
    levels: Entity<Levels>,
    /// A development instance never writes settings; its tiles cycle locally.
    dock_override: Option<EdgeMode>,
    notch_override: Option<EdgeMode>,
    volume_drag: DragState,
    brightness_drag: DragState,
    hovered_row: Option<u8>,
    was_shown: bool,
    last_poll: Option<Instant>,
    wifi_debounce: Option<Task<()>>,
    bt_debounce: Option<Task<()>>,
    _poll: Task<()>,
}

impl CommandCenter {
    fn new(cx: &mut Context<Self>) -> Self {
        let weak = cx.entity().downgrade();
        state::on_event(cx, move |ev, cx| {
            let _ = weak.update(cx, |this, cx| this.on_event(ev, cx));
        });
        cx.observe_global::<Settings>(|_, cx| cx.notify()).detach();
        cx.observe_global::<Theme>(|_, cx| cx.notify()).detach();
        // Wi-Fi changes made outside Bloom are polled every 5 s while the panel is shown
        // (`refreshWifiStatus` interval), and once whenever it opens.
        let poll = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let Ok(()) = this.update(cx, |this, cx| this.tick(cx)) else {
                break;
            };
        });
        let levels = levels::levels(cx);
        cx.observe(&levels, |_, _, cx| cx.notify()).detach();
        let mut this = Self {
            wifi: None,
            bluetooth: true,
            bt_names: Vec::new(),
            saver: false,
            levels,
            dock_override: None,
            notch_override: None,
            volume_drag: DragState::default(),
            brightness_drag: DragState::default(),
            hovered_row: None,
            was_shown: false,
            last_poll: None,
            wifi_debounce: None,
            bt_debounce: None,
            _poll: poll,
        };
        this.load(cx);
        this.refresh_wifi(3, cx);
        this
    }

    /// Seeds the Bluetooth radio (`get_bluetooth_state` on mount).
    fn load(&mut self, cx: &mut Context<Self>) {
        let task = cx
            .background_executor()
            .spawn(async move { platform::bluetooth::radio_enabled().ok() });
        cx.spawn(async move |this, cx| {
            let bt = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(bt) = bt {
                    this.bluetooth = bt;
                }
                this.refresh_bt_names(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let shown = super::is_shown(cx, PanelId::CommandCenter);
        let now = Instant::now();
        let due = self
            .last_poll
            .is_none_or(|t| now.duration_since(t) >= Duration::from_secs(5));
        if shown && (!self.was_shown || due) {
            self.last_poll = Some(now);
            self.refresh_wifi(0, cx);
            self.refresh_saver(cx);
        }
        self.was_shown = shown;
    }

    /// `refreshWifiStatus`, retried `retries` times (1 s, 2 s, …) while the WLAN service
    /// is still starting.
    fn refresh_wifi(&mut self, retries: u32, cx: &mut Context<Self>) {
        let task = cx
            .background_executor()
            .spawn(async move { platform::wifi::status() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let failed = result.is_err();
            let _ = this.update(cx, |this, cx| {
                if let Ok(status) = result {
                    if this.wifi.as_ref() != Some(&status) {
                        this.wifi = Some(status);
                        cx.notify();
                    }
                }
            });
            if failed && retries > 0 {
                cx.background_executor()
                    .timer(Duration::from_secs(u64::from(4 - retries.min(3))))
                    .await;
                let _ = this.update(cx, |this, cx| this.refresh_wifi(retries - 1, cx));
            }
        })
        .detach();
    }

    fn refresh_saver(&mut self, cx: &mut Context<Self>) {
        if !platform::modules::battery_enabled() {
            self.saver = false;
            return;
        }
        let task = cx
            .background_executor()
            .spawn(async move { platform::devices::battery::saver_enabled().unwrap_or(false) });
        cx.spawn(async move |this, cx| {
            let saver = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.saver != saver {
                    this.saver = saver;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn refresh_bt_names(&mut self, cx: &mut Context<Self>) {
        if !self.bluetooth {
            self.bt_names.clear();
            return;
        }
        let task = cx.background_executor().spawn(async move {
            platform::bluetooth::list_devices().map(|list| {
                list.into_iter()
                    .filter(|d| d.connected)
                    .map(|d| d.name)
                    .collect::<Vec<_>>()
            })
        });
        cx.spawn(async move |this, cx| {
            if let Ok(names) = task.await {
                let _ = this.update(cx, |this, cx| {
                    this.bt_names = names;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn on_event(&mut self, ev: &Event, cx: &mut Context<Self>) {
        match ev {
            Event::WifiChanged => {
                self.wifi_debounce = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(300))
                        .await;
                    let _ = this.update(cx, |this, cx| this.refresh_wifi(0, cx));
                }));
            }
            Event::BluetoothChanged => {
                self.bt_debounce = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(400))
                        .await;
                    let task = cx
                        .background_executor()
                        .spawn(async move { platform::bluetooth::radio_enabled().ok() });
                    let enabled = task.await;
                    let _ = this.update(cx, |this, cx| {
                        if let Some(on) = enabled {
                            this.bluetooth = on;
                        }
                        this.refresh_bt_names(cx);
                        cx.notify();
                    });
                }));
            }
            _ => {}
        }
    }

    // ---- actions -------------------------------------------------------------------------

    /// `toggleWifi`: optimistic, rolled back on failure, re-read after 800 ms.
    fn toggle_wifi(&mut self, cx: &mut Context<Self>) {
        let previous = self.wifi.clone();
        let on = !previous.as_ref().is_some_and(|s| s.enabled);
        self.wifi = Some(WifiStatus {
            enabled: on,
            connected: on && previous.as_ref().is_some_and(|s| s.connected),
            ssid: if on {
                previous.as_ref().and_then(|s| s.ssid.clone())
            } else {
                None
            },
            available: previous.as_ref().is_none_or(|s| s.available),
            ethernet: previous.as_ref().is_some_and(|s| s.ethernet),
        });
        cx.notify();
        let task = cx
            .background_executor()
            .spawn(async move { platform::wifi::set_enabled(on) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            if result.is_err() {
                let _ = this.update(cx, |this, cx| {
                    this.wifi = previous;
                    cx.notify();
                });
                return;
            }
            cx.background_executor()
                .timer(Duration::from_millis(800))
                .await;
            let _ = this.update(cx, |this, cx| this.refresh_wifi(0, cx));
        })
        .detach();
    }

    fn toggle_bluetooth(&mut self, cx: &mut Context<Self>) {
        let on = !self.bluetooth;
        self.bluetooth = on;
        if !on {
            self.bt_names.clear();
        }
        cx.notify();
        let task = cx
            .background_executor()
            .spawn(async move { platform::bluetooth::set_radio_enabled(on) });
        cx.spawn(async move |this, cx| {
            let ok = task.await.is_ok();
            let _ = this.update(cx, |this, cx| {
                if ok {
                    this.refresh_bt_names(cx);
                } else {
                    this.bluetooth = !on;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn dock_mode(&self, cx: &App) -> EdgeMode {
        self.dock_override
            .unwrap_or_else(|| Settings::global(cx).dock_mode())
    }

    fn notch_mode(&self, cx: &App) -> EdgeMode {
        self.notch_override
            .unwrap_or_else(|| Settings::global(cx).notch_mode())
    }

    /// `toggleDockModeSetting` / `toggleNotchModeSetting`: the dock and notch apply the
    /// saved value themselves (`SettingChanged`).
    fn cycle(&mut self, notch: bool, cx: &mut Context<Self>) {
        let next = next_mode(if notch {
            self.notch_mode(cx)
        } else {
            self.dock_mode(cx)
        });
        let key = if notch {
            "bloom-notch-mode"
        } else {
            "bloom-dock-mode"
        };
        if may_write_settings() {
            if let Err(e) = Settings::set(key, Some(mode_value(next))) {
                eprintln!("bloom: saving {key} failed: {e}");
            }
        } else if notch {
            self.notch_override = Some(next);
        } else {
            self.dock_override = Some(next);
        }
        cx.notify();
    }

    fn open_uri(uri: &'static str) {
        std::thread::spawn(move || {
            let _ = platform::util::open_path(uri);
        });
    }
}

// ---- rendering ---------------------------------------------------------------------------

fn scale(cx: &App) -> f32 {
    Settings::global(cx).scale()
}

/// The `›` button of a tile: its label and action.
type MoreFn = Box<dyn Fn(&mut App)>;

/// `.cc-pill-tile` with its icon wrapper, title, status and optional `›` button.
#[allow(clippy::too_many_arguments)]
fn pill(
    id: &'static str,
    p: &Palette,
    s: f32,
    active: bool,
    icon: SfIconName,
    icon_opacity: f32,
    title: String,
    status: String,
    more: Option<(String, MoreFn)>,
) -> gpui::Stateful<gpui::Div> {
    let fg = if active {
        glass::control_fg(p, GlassState::Active)
    } else {
        p.text.hsla()
    };
    let status_color: Hsla = if active {
        p.bg.with_alpha(0.5).hsla()
    } else {
        p.text_muted.hsla()
    };
    let wrapper = div()
        .size(rems(22.))
        .flex_none()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(p.group_bg.hsla())
        .shadow(vec![gpui::BoxShadow::new(
            px(0.),
            px(1.),
            glass::rgba(255, 255, 255, 0.12),
        )
        .inset()])
        .child(
            div()
                .opacity(icon_opacity)
                .child(SfIcon::new(icon).height(12. * s).color(fg)),
        );
    let base = div()
        .id(id)
        .h(rems(36.))
        .flex()
        .items_center()
        .gap(rems(8.))
        .pl(rems(8.))
        .pr(rems(10.))
        .py(rems(6.))
        .rounded_full()
        .cursor_pointer()
        .min_w_0();
    let state = if active {
        GlassState::Active
    } else {
        GlassState::Rest
    };
    let p2 = *p;
    let base = glass::control(base, p, state).when(!active, |d| {
        d.hover(move |st| glass::control(st, &p2, GlassState::Hover))
    });
    base.child(wrapper)
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .flex_1()
                .overflow_hidden()
                .child(
                    div()
                        .text_size(rems(9.))
                        .line_height(rems(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg)
                        .whitespace_nowrap()
                        .child(title),
                )
                .child(
                    div()
                        .text_size(rems(7.5))
                        .line_height(rems(9.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(status_color)
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(status),
                ),
        )
        .when_some(more, |d, (label, on_more)| {
            let hover_bg = p.group_bg.hsla();
            d.child(
                div()
                    .id(SharedString::from(format!("{id}-more")))
                    .ml_auto()
                    .size(rems(18.))
                    .flex_none()
                    .rounded(rems(6.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity(0.55)
                    .hover(move |st| st.opacity(1.).bg(hover_bg))
                    .tooltip(crate::ui::tooltip(label))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        on_more(cx);
                    })
                    .child(Icon::new(IconName::ChevronRight).size(12. * s).color(fg)),
            )
        })
}

/// `.cc-circular-btn`.
#[allow(clippy::too_many_arguments)]
fn round_button(
    id: &'static str,
    p: &Palette,
    s: f32,
    icon: SfIconName,
    icon_size: f32,
    active: bool,
    title: String,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let state = if active {
        GlassState::Active
    } else {
        GlassState::Rest
    };
    let fg = if active {
        glass::control_fg(p, GlassState::Active)
    } else {
        p.text_muted.hsla()
    };
    let p2 = *p;
    let text = p.text.hsla();
    glass::control(
        div()
            .id(id)
            .size(rems(34.))
            .flex_none()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer(),
        p,
        state,
    )
    .when(!active, |d| {
        d.hover(move |st| glass::control(st, &p2, GlassState::Hover).text_color(text))
    })
    .tooltip(crate::ui::tooltip(title))
    .on_click(move |_, _, cx| {
        cx.stop_propagation();
        on_click(cx);
    })
    .child(SfIcon::new(icon).height(icon_size * s).color(fg))
}

impl CommandCenter {
    #[allow(clippy::too_many_arguments)]
    fn slider_row(
        &self,
        row: u8,
        p: &Palette,
        s: f32,
        icon: IconName,
        label: String,
        toggle_title: String,
        value: f32,
        percent: u32,
        drag: &DragState,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let hovered = self.hovered_row == Some(row);
        let fill = div()
            .absolute()
            .left_0()
            .top_0()
            .h_full()
            .w(relative(value.clamp(0., 1.)))
            .rounded(rems(4.))
            .bg(glass::vgradient(p.text.hsla(), glass::text_mix(p, 0.8)))
            .shadow(vec![gpui::BoxShadow::new(
                px(0.),
                px(1.),
                glass::rgba(255, 255, 255, 0.5),
            )
            .inset()]);
        let entity = cx.entity().downgrade();
        let hit = track::hit_area(("cc-slider-hit", row as usize), drag, move |v, _, _, cx| {
            let _ = entity.update(cx, |this, cx| {
                this.levels.update(cx, |l, cx| {
                    if row == 0 {
                        l.set_volume(v, cx);
                    } else {
                        l.set_brightness((v * 100.).round() as u32, cx);
                    }
                });
            });
        });
        let muted = p.text_muted.hsla();
        let text = p.text.hsla();
        let pressed = value <= 0.;
        let hover_bg = glass::text_mix(p, 0.12);
        div()
            .id(("cc-slider-row", row as usize))
            .w_full()
            .h(rems(20.))
            .flex()
            .items_center()
            .gap(rems(10.))
            .on_hover(cx.listener(move |this, h: &bool, _, cx| {
                let next = if *h { Some(row) } else { None };
                if *h || this.hovered_row == Some(row) {
                    this.hovered_row = next;
                    cx.notify();
                }
            }))
            .child(
                div()
                    .w(rems(86.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(rems(6.))
                    .text_size(rems(9.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(muted)
                    .child(
                        div()
                            .id(("cc-level-toggle", row as usize))
                            .size(rems(22.))
                            .flex_none()
                            .rounded(rems(5.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .when(pressed, |d| d.bg(hover_bg))
                            .hover(move |st| st.bg(hover_bg))
                            .tooltip(crate::ui::tooltip(toggle_title))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.levels.update(cx, |l, cx| {
                                    if row == 0 {
                                        l.toggle_volume(cx);
                                    } else {
                                        l.toggle_brightness(cx);
                                    }
                                });
                            }))
                            .child(
                                div()
                                    .opacity(0.7)
                                    .child(Icon::new(icon).size(12. * s).color(text)),
                            ),
                    )
                    .child(label),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .h(rems(8.))
                    .rounded(rems(4.))
                    .bg(if hovered {
                        glass::text_mix(p, 0.14)
                    } else {
                        glass::text_mix(p, 0.10)
                    })
                    .shadow(vec![
                        gpui::BoxShadow::new(px(0.), px(1.), glass::rgba(0, 0, 0, 0.3))
                            .blur_radius(px(2.))
                            .inset(),
                        gpui::BoxShadow::new(px(0.), px(1.), glass::rgba(255, 255, 255, 0.06)),
                    ])
                    .child(fill)
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .w_full()
                            .top(rems(-6.))
                            .h(rems(18.))
                            .child(hit),
                    ),
            )
            .child(
                div()
                    .w(rems(28.))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .text_size(rems(9.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if hovered { text } else { muted })
                    .child(format!("{percent}%")),
            )
    }
}

impl Render for CommandCenter {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p: Palette = Theme::global(cx).palette;
        let s = scale(cx);
        let wifi = self.wifi.clone();
        let ethernet = wifi.as_ref().is_some_and(|w| w.ethernet);
        let wifi_on = wifi.as_ref().is_some_and(|w| w.enabled);
        let wifi_connected = wifi.as_ref().is_some_and(|w| w.connected);
        let wifi_available = wifi.as_ref().is_none_or(|w| w.available);

        let network = if ethernet {
            let title = if wifi_connected {
                t!("notch.commandCenter.ethernetAndWifi")
            } else {
                t!("notch.commandCenter.ethernet")
            };
            let status = if wifi_connected {
                wifi.as_ref()
                    .and_then(|w| w.ssid.clone())
                    .unwrap_or_else(|| t!("notch.commandCenter.connected"))
            } else {
                t!("notch.commandCenter.connected")
            };
            pill(
                "cc-network",
                &p,
                s,
                true,
                SfIconName::CcEthernet,
                1.,
                title,
                status,
                wifi_available.then(|| {
                    (
                        t!("ui.app.wiFiNetworks"),
                        Box::new(|cx: &mut App| super::show(cx, PanelId::Wifi)) as MoreFn,
                    )
                }),
            )
            .tooltip(crate::ui::tooltip(t!(
                "notch.commandCenter.openEthernetSettings"
            )))
            .on_click(|_, _, cx| {
                cx.stop_propagation();
                Self::open_uri("ms-settings:network-ethernet");
            })
            .when(wifi_available, |d| {
                d.on_mouse_down(MouseButton::Right, |_, _, cx| {
                    cx.stop_propagation();
                    super::show(cx, PanelId::Wifi);
                })
            })
        } else {
            let opacity = if !wifi_on {
                0.4
            } else if wifi_connected {
                1.
            } else {
                0.7
            };
            pill(
                "cc-network",
                &p,
                s,
                wifi_on,
                SfIconName::CcWifi,
                opacity,
                t!("notch.commandCenter.wifi"),
                wifi_status_text(wifi.as_ref()),
                Some((
                    t!("ui.app.wiFiNetworks"),
                    Box::new(|cx: &mut App| super::show(cx, PanelId::Wifi)),
                )),
            )
            .tooltip(crate::ui::tooltip(t!(
                "ui.app.leftClickToToggleRightClickForNetworks"
            )))
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.toggle_wifi(cx);
            }))
            .on_mouse_down(MouseButton::Right, |_, _, cx| {
                cx.stop_propagation();
                super::show(cx, PanelId::Wifi);
            })
        };

        let fixed = t!("common.behavior.fixed");
        let smart = t!("common.behavior.smart");
        let peek = t!("common.behavior.peek");
        let dock_mode = self.dock_mode(cx);
        let dock = pill(
            "cc-dock",
            &p,
            s,
            dock_mode == EdgeMode::Fixed,
            SfIconName::CcDock,
            1.,
            t!("notch.commandCenter.dockMode"),
            mode_label(dock_mode),
            None,
        )
        .tooltip(crate::ui::tooltip(t!(
            "notch.commandCenter.cycleDockMode",
            fixed = fixed.clone(),
            smart = smart.clone(),
            peek = peek.clone()
        )))
        .on_click(cx.listener(|this, _, _, cx| {
            cx.stop_propagation();
            this.cycle(false, cx);
        }));

        let bluetooth = pill(
            "cc-bluetooth",
            &p,
            s,
            self.bluetooth,
            SfIconName::CcBluetooth,
            1.,
            t!("notch.commandCenter.bluetooth"),
            bluetooth_status_text(self.bluetooth, &self.bt_names),
            Some((
                t!("ui.app.bluetoothDevices"),
                Box::new(|cx: &mut App| super::show(cx, PanelId::Bluetooth)),
            )),
        )
        .tooltip(crate::ui::tooltip(t!(
            "ui.app.leftClickToToggleRightClickForDevices"
        )))
        .on_click(cx.listener(|this, _, _, cx| {
            cx.stop_propagation();
            this.toggle_bluetooth(cx);
        }))
        .on_mouse_down(MouseButton::Right, |_, _, cx| {
            cx.stop_propagation();
            super::show(cx, PanelId::Bluetooth);
        });

        let notch_mode = self.notch_mode(cx);
        let notch = pill(
            "cc-notch",
            &p,
            s,
            notch_mode == EdgeMode::Fixed,
            SfIconName::CcNotch,
            1.,
            t!("notch.commandCenter.notchMode"),
            mode_label(notch_mode),
            None,
        )
        .tooltip(crate::ui::tooltip(t!(
            "notch.commandCenter.cycleNotchMode",
            fixed = fixed,
            smart = smart,
            peek = peek
        )))
        .on_click(cx.listener(|this, _, _, cx| {
            cx.stop_propagation();
            this.cycle(true, cx);
        }));

        let grid = div()
            .w_full()
            .h(rems(82.))
            .flex()
            .flex_col()
            .gap(rems(10.))
            .child(
                div()
                    .flex()
                    .gap(rems(10.))
                    .child(div().flex_1().min_w_0().child(network))
                    .child(div().flex_1().min_w_0().child(dock)),
            )
            .child(
                div()
                    .flex()
                    .gap(rems(10.))
                    .child(div().flex_1().min_w_0().child(bluetooth))
                    .child(div().flex_1().min_w_0().child(notch)),
            );

        let battery_module = platform::modules::battery_enabled();
        let saver_state = if self.saver {
            t!("notch.commandCenter.on")
        } else {
            t!("notch.commandCenter.off")
        };
        let actions = div()
            .w_full()
            .px(rems(4.))
            .flex()
            .items_center()
            .justify_between()
            .child(round_button(
                "cc-dnd",
                &p,
                s,
                SfIconName::CcMoon,
                18.,
                false,
                t!("ui.app.doNotDisturbOpenWindowsNotificationSettings"),
                |_| Self::open_uri("ms-settings:notifications"),
            ))
            .when(battery_module, |d| {
                d.child(round_button(
                    "cc-saver",
                    &p,
                    s,
                    SfIconName::CcBatterySaver,
                    18.,
                    self.saver,
                    t!("notch.commandCenter.energySaver", state = saver_state),
                    |_| {
                        std::thread::spawn(|| {
                            let _ = platform::devices::battery::open_saver_settings();
                        });
                    },
                ))
            })
            .child(round_button(
                "cc-tray",
                &p,
                s,
                SfIconName::CcTray,
                14.,
                false,
                t!("notch.commandCenter.systemTray"),
                |cx| super::show(cx, PanelId::Tray),
            ))
            .child(round_button(
                "cc-notifications",
                &p,
                s,
                SfIconName::CcBell,
                14.,
                false,
                t!("notch.commandCenter.notificationCenter"),
                |_| {
                    std::thread::spawn(platform::system::open_notification_center);
                },
            ))
            .child(round_button(
                "cc-settings",
                &p,
                s,
                SfIconName::CcSettings,
                14.,
                false,
                t!("notch.commandCenter.bloomSettings"),
                |_| platform::bus::emit(Event::OpenSettings),
            ))
            .child(round_button(
                "cc-restart",
                &p,
                s,
                SfIconName::CcReload,
                14.,
                false,
                t!("notch.commandCenter.restartBloom"),
                |_| platform::bus::emit(Event::RestartRequested),
            ));

        let levels = self.levels.read(cx);
        let (volume, brightness) = (levels.display_volume(), levels.brightness);
        let volume_toggle = if volume > 0. {
            t!("ui.app.muteVolume")
        } else {
            t!("ui.app.restoreVolume")
        };
        let volume_drag = self.volume_drag.clone();
        let volume_row = self.slider_row(
            0,
            &p,
            s,
            volume_icon(volume),
            t!("notch.music.volume"),
            volume_toggle,
            volume,
            (volume * 100.).round() as u32,
            &volume_drag,
            cx,
        );
        let sliders = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(rems(10.))
            .child(volume_row)
            .when(platform::modules::brightness_enabled(), |d| {
                let b = brightness;
                let title = if b > 0 {
                    t!("ui.app.minimizeBrightness")
                } else {
                    t!("ui.app.restoreBrightness")
                };
                let drag = self.brightness_drag.clone();
                d.child(self.slider_row(
                    1,
                    &p,
                    s,
                    brightness_icon(b),
                    t!("notch.commandCenter.brightness"),
                    title,
                    b as f32 / 100.,
                    b,
                    &drag,
                    cx,
                ))
            });
        div()
            .id("command-center")
            .size_full()
            .pt(rems(14.))
            .px(rems(20.))
            .pb(rems(18.))
            .flex()
            .flex_col()
            .justify_between()
            .items_center()
            .text_color(p.text.hsla())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(grid)
            .child(actions)
            .child(sliders)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_cycle_fixed_smart_peek() {
        assert_eq!(next_mode(EdgeMode::Fixed), EdgeMode::Smart);
        assert_eq!(next_mode(EdgeMode::Smart), EdgeMode::Peek);
        assert_eq!(next_mode(EdgeMode::Peek), EdgeMode::Fixed);
    }

    #[test]
    fn level_icons_follow_the_tsx_thresholds() {
        assert_eq!(volume_icon(0.), IconName::VolumeX);
        assert_eq!(volume_icon(0.2), IconName::Volume);
        assert_eq!(volume_icon(0.5), IconName::Volume1);
        assert_eq!(volume_icon(0.9), IconName::Volume2);
        assert_eq!(brightness_icon(10), IconName::SunDim);
        assert_eq!(brightness_icon(50), IconName::SunMedium);
        assert_eq!(brightness_icon(90), IconName::Sun);
    }

    #[test]
    fn tile_status_lines() {
        assert_eq!(wifi_status_text(None), "…");
        let mut s = WifiStatus {
            enabled: true,
            connected: true,
            ssid: Some("Home".into()),
            available: true,
            ethernet: false,
        };
        assert_eq!(wifi_status_text(Some(&s)), "Home");
        s.connected = false;
        assert_eq!(wifi_status_text(Some(&s)), "Not connected");
        s.enabled = false;
        assert_eq!(wifi_status_text(Some(&s)), "Off");
        assert_eq!(bluetooth_status_text(false, &[]), "Off");
        assert_eq!(bluetooth_status_text(true, &[]), "On");
        assert_eq!(bluetooth_status_text(true, &["Buds".into()]), "Buds");
        assert_eq!(
            bluetooth_status_text(true, &["A".into(), "B".into()]),
            "2 connected"
        );
    }
}
