//! Wi-Fi networks (`src/components/WifiPanel.tsx`), opened from the Command Center's Wi-Fi
//! tile: the radio switch, a scan button, the networks with their signal, and per network
//! connect (with a password field for personal networks), disconnect and forget.
use std::time::Duration;

use gpui::{div, prelude::*, rems, App, Context, Entity, Focusable, SharedString, Task, Window};

use super::style;
use super::watch_shown;
use crate::notch::panels::{self, PanelId};
use crate::platform::bus::Event;
use crate::platform::wifi::{self, WifiNetwork, WifiNetworkList};
use crate::state::theme::ColorExt;
use crate::state::{self, Theme};
use crate::t;
use crate::ui::{IconName, TextInput, TextInputEvent};
use crate::win;

/// Personal networks take a typed password; anything else that isn't open (work networks
/// with sign-in, WEP) is handed to Windows Settings.
fn personal(security: &str) -> bool {
    matches!(security, "wpa" | "wpa2" | "wpa3")
}

/// The text of a backend error code.
pub fn error_text(code: &str) -> String {
    let key = match code {
        "wrong-password" => "ui.wifiPanel.wrongPassword",
        "password-required" => "ui.wifiPanel.enterThePassword",
        "password-length" => "ui.wifiPanel.wiFiPasswordsAre8To63Characters",
        "unsupported" => "ui.wifiPanel.connectToThisNetworkInWindowsSettings",
        "not-found" => "ui.wifiPanel.thisNetworkIsOutOfRange",
        "timeout" => "ui.wifiPanel.couldnTConnectInTime",
        "no-adapter" => "ui.wifiPanel.noWiFiAdapterFound",
        "location-denied" => "ui.wifiPanel.locationAccessIsOff",
        other => return other.to_owned(),
    };
    t!(key)
}

fn signal_icon(signal: u32) -> IconName {
    match signal {
        75.. => IconName::Wifi,
        50.. => IconName::WifiHigh,
        25.. => IconName::WifiLow,
        _ => IconName::WifiZero,
    }
}

/// What a selected network's actions are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Actions {
    /// Enterprise/WEP networks that aren't saved: Windows Settings connects them.
    Windows,
    /// Connect (or disconnect), forget when saved; `password` shows the field.
    Connect { password: bool },
}

pub fn actions_for(n: &WifiNetwork, ask_password: bool) -> Actions {
    if !n.saved && n.security != "open" && !personal(n.security) {
        return Actions::Windows;
    }
    Actions::Connect {
        password: ((!n.saved && personal(n.security)) || ask_password) && !n.connected,
    }
}

pub struct WifiPanel {
    shown: bool,
    /// The radio is on (`None` until the first read).
    enabled: Option<bool>,
    list: Option<WifiNetworkList>,
    scanning: bool,
    selected: Option<String>,
    /// A saved network whose stored password stopped working also gets a field.
    ask_password: Option<String>,
    busy: Option<String>,
    error: Option<(String, String)>,
    password: Entity<TextInput>,
    pinned: bool,
    scan_fallback: Option<Task<()>>,
    debounce: Option<Task<()>>,
}

impl WifiPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let password = cx.new(|cx| {
            let mut input = TextInput::new(t!("ui.wifiPanel.password"), cx);
            input.set_masked(true, cx);
            input.set_text_size(rems(11.), rems(16.), cx);
            input
        });
        cx.subscribe(&password, |this, _, ev: &TextInputEvent, cx| match ev {
            TextInputEvent::Submit(text) if !text.is_empty() => {
                if let Some(n) = this.selected_network() {
                    this.connect(n, true, cx);
                }
            }
            TextInputEvent::Cancel => this.collapse(cx),
            _ => cx.notify(),
        })
        .detach();
        let weak = cx.entity().downgrade();
        state::on_event(cx, move |ev, cx| {
            if matches!(ev, Event::WifiChanged) {
                let _ = weak.update(cx, |this, cx| this.on_changed(cx));
            }
        });
        watch_shown(cx, PanelId::Wifi, |this, shown, cx| {
            this.set_shown(shown, cx)
        });
        Self {
            shown: false,
            enabled: None,
            list: None,
            scanning: false,
            selected: None,
            ask_password: None,
            busy: None,
            error: None,
            password,
            pinned: false,
            scan_fallback: None,
            debounce: None,
        }
    }

    fn set_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        self.shown = shown;
        if shown && super::dev_mock() {
            self.mock(cx);
        } else if shown {
            self.refresh_status(cx);
            self.refresh(cx);
            self.scan(cx);
        } else {
            // Unmounting the web view reset its state.
            self.collapse(cx);
            self.scanning = false;
            self.scan_fallback = None;
            self.debounce = None;
        }
    }

    fn mock(&mut self, cx: &mut Context<Self>) {
        let net = |ssid: &str, signal, security, connected, saved| WifiNetwork {
            ssid: ssid.into(),
            signal,
            security,
            connected,
            saved,
        };
        self.enabled = Some(true);
        self.list = Some(WifiNetworkList {
            networks: vec![
                net("Home", 90, "wpa2", true, true),
                net("Cafe Guest", 60, "open", false, false),
                net("Neighbour 5G", 40, "wpa3", false, false),
                net("Office", 20, "enterprise", false, false),
            ],
            location_denied: false,
        });
        self.selected = Some("Neighbour 5G".into());
        self.error = Some(("Neighbour 5G".into(), error_text("wrong-password")));
        cx.notify();
    }

    fn on_changed(&mut self, cx: &mut Context<Self>) {
        if !self.shown {
            return;
        }
        self.debounce = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.scanning = false;
                this.refresh(cx);
                this.refresh_status(cx);
            });
        }));
    }

    fn refresh_status(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let status = cx
                .background_executor()
                .spawn(async { wifi::status() })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Ok(s) = status {
                    this.enabled = Some(s.enabled);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let list = cx
                .background_executor()
                .spawn(async { wifi::list_networks() })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.list = Some(list.unwrap_or_else(|e| {
                    eprintln!("bloom: wifi list failed: {e}");
                    WifiNetworkList {
                        networks: Vec::new(),
                        location_denied: false,
                    }
                }));
                cx.notify();
            });
        })
        .detach();
    }

    fn scan(&mut self, cx: &mut Context<Self>) {
        self.scanning = true;
        // Results arrive as a WifiChanged event; stop the spinner regardless.
        self.scan_fallback = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(8)).await;
            let _ = this.update(cx, |this, cx| {
                this.scanning = false;
                cx.notify();
            });
        }));
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async { wifi::scan() }).await;
            if let Err(e) = result {
                eprintln!("bloom: wifi scan failed: {e}");
                let _ = this.update(cx, |this, cx| {
                    this.scanning = false;
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn toggle_radio(&mut self, cx: &mut Context<Self>) {
        let Some(previous) = self.enabled else {
            return;
        };
        let next = !previous;
        self.enabled = Some(next);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { wifi::set_enabled(next) })
                .await;
            if let Err(e) = result {
                eprintln!("bloom: wifi toggle failed: {e}");
                let _ = this.update(cx, |this, cx| {
                    this.enabled = Some(previous);
                    cx.notify();
                });
                return;
            }
            // The radio and association take a moment to settle.
            cx.background_executor()
                .timer(Duration::from_millis(800))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.refresh_status(cx);
                if next {
                    this.refresh(cx);
                    this.scan(cx);
                }
            });
        })
        .detach();
    }

    fn set_pinned(&mut self, pinned: bool, cx: &mut Context<Self>) {
        if self.pinned != pinned {
            self.pinned = pinned;
            panels::set_pinned(cx, pinned);
        }
    }

    fn collapse(&mut self, cx: &mut Context<Self>) {
        self.selected = None;
        self.ask_password = None;
        self.error = None;
        self.password.update(cx, |input, cx| input.set_text("", cx));
        self.set_pinned(false, cx);
        cx.notify();
    }

    fn selected_network(&self) -> Option<WifiNetwork> {
        let ssid = self.selected.as_ref()?;
        self.list
            .as_ref()?
            .networks
            .iter()
            .find(|n| &n.ssid == ssid)
            .cloned()
    }

    fn toggle_row(&mut self, n: &WifiNetwork, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.as_deref() == Some(&n.ssid) {
            self.collapse(cx);
            return;
        }
        self.collapse(cx);
        self.selected = Some(n.ssid.clone());
        if let Actions::Connect { password: true } = actions_for(n, false) {
            self.focus_password(window, cx);
        }
    }

    /// Takes the keyboard for the password field (the notch never activates on its own)
    /// and keeps the notch open while typing.
    fn focus_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        win::focus(win::hwnd_of(window));
        let handle = self.password.focus_handle(cx);
        window.focus(&handle, cx);
        self.set_pinned(true, cx);
    }

    fn connect(&mut self, n: WifiNetwork, with_password: bool, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let password = with_password.then(|| self.password.read(cx).text().to_string());
        self.busy = Some(n.ssid.clone());
        self.error = None;
        cx.notify();
        let ssid = n.ssid.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { wifi::connect(ssid, password) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = None;
                match result {
                    Ok(()) => this.collapse(cx),
                    Err(code) => {
                        if n.saved && personal(n.security) && !with_password {
                            this.ask_password = Some(n.ssid.clone());
                            this.set_pinned(true, cx);
                        }
                        this.error = Some((n.ssid.clone(), error_text(&code)));
                    }
                }
                this.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn disconnect(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async { wifi::disconnect() })
                .await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(()) => this.collapse(cx),
                Err(e) => eprintln!("bloom: wifi disconnect failed: {e}"),
            });
        })
        .detach();
    }

    fn forget(&mut self, n: WifiNetwork, cx: &mut Context<Self>) {
        let ssid = n.ssid.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { wifi::forget(ssid) })
                .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => this.collapse(cx),
                    Err(code) => this.error = Some((n.ssid.clone(), error_text(&code))),
                }
                this.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn status_text(&self, n: &WifiNetwork) -> String {
        if self.busy.as_deref() == Some(&n.ssid) {
            t!("ui.bluetoothPanel.connecting")
        } else if n.connected {
            t!("notch.commandCenter.connected")
        } else if n.saved {
            t!("ui.wifiPanel.saved")
        } else if n.security == "open" {
            t!("ui.dock.open")
        } else {
            t!("ui.wifiPanel.secured")
        }
    }

    fn render_actions(
        &self,
        n: &WifiNetwork,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let p = Theme::global(cx).palette;
        let busy = self.busy.as_deref() == Some(&n.ssid);
        let ask = self.ask_password.as_deref() == Some(&n.ssid);
        match actions_for(n, ask) {
            Actions::Windows => style::row_actions()
                .child(
                    style::note(&p).child(t!("ui.wifiPanel.thisNetworkNeedsASignInWindowsHandles")),
                )
                .child(style::button_row().child(style::button(
                    "wifi-windows",
                    &p,
                    t!("dock.options.openSettings"),
                    false,
                    false,
                    |_, _, _| open_page("wifi"),
                ))),
            Actions::Connect { password } => {
                let typed = !self.password.read(cx).text().is_empty();
                let focused = self.password.focus_handle(cx).is_focused(window);
                let connect = {
                    let n = n.clone();
                    cx.listener(move |this, _, _, cx| this.connect(n.clone(), password, cx))
                };
                let primary: gpui::AnyElement = if busy {
                    style::spinner("wifi-busy", 13., crate::ui::kiri::on_accent(&p))
                        .into_any_element()
                } else {
                    t!("ui.bluetoothPanel.connect").into_any_element()
                };
                style::row_actions()
                    .when(password, |d| {
                        d.child(
                            style::input_box(&p, self.password.clone(), focused)
                                .when(busy, |d| d.opacity(0.6)),
                        )
                    })
                    .child(
                        style::button_row()
                            .child(if n.connected {
                                style::button(
                                    "wifi-disconnect",
                                    &p,
                                    t!("ui.bluetoothPanel.disconnect"),
                                    false,
                                    false,
                                    cx.listener(|this, _, _, cx| this.disconnect(cx)),
                                )
                            } else {
                                style::button(
                                    "wifi-connect",
                                    &p,
                                    primary,
                                    true,
                                    busy || (password && !typed),
                                    connect,
                                )
                            })
                            .when(n.saved, |d| {
                                let n = n.clone();
                                d.child(style::button(
                                    "wifi-forget",
                                    &p,
                                    t!("ui.wifiPanel.forget"),
                                    false,
                                    busy,
                                    cx.listener(move |this, _, _, cx| this.forget(n.clone(), cx)),
                                ))
                            }),
                    )
            }
        }
    }

    fn render_body(&self, window: &Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let p = Theme::global(cx).palette;
        let muted = p.text_muted.hsla();
        if self.enabled == Some(false) {
            return style::empty(&p)
                .child(t!("ui.wifiPanel.wiFiIsOff"))
                .into_any_element();
        }
        let Some(list) = &self.list else {
            return style::empty(&p)
                .child(style::spinner("wifi-loading", 18., muted))
                .into_any_element();
        };
        if list.location_denied {
            return style::empty(&p)
                .child(style::icon(IconName::MapPin, 18., muted))
                .child(t!(
                    "ui.wifiPanel.windowsOnlyListsWiFiNetworksForAppsWithLocation"
                ))
                .child(style::button(
                    "wifi-location",
                    &p,
                    t!("ui.wifiPanel.locationSettings"),
                    false,
                    false,
                    |_, _, _| open_page("location"),
                ))
                .into_any_element();
        }
        if list.networks.is_empty() {
            return style::empty(&p)
                .child(if self.scanning {
                    t!("ui.wifiPanel.lookingForNetworks")
                } else {
                    t!("ui.wifiPanel.noNetworksFound")
                })
                .into_any_element();
        }
        let mut rows = Vec::with_capacity(list.networks.len());
        for (i, n) in list.networks.iter().enumerate() {
            let expanded = self.selected.as_deref() == Some(&n.ssid);
            let main = {
                let n2 = n.clone();
                style::row_main(("wifi-row-main", i), &p, expanded, true)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.toggle_row(&n2, window, cx)
                    }))
                    .child(style::row_icon(&p, signal_icon(n.signal), n.connected))
                    .child(style::row_text(
                        &p,
                        SharedString::from(n.ssid.clone()),
                        self.status_text(n),
                    ))
                    .when(n.security != "open", |d| {
                        d.child(style::icon(
                            IconName::Lock,
                            11.,
                            p.text_muted.with_alpha(0.45).hsla(),
                        ))
                    })
            };
            let error = self
                .error
                .as_ref()
                .filter(|(ssid, _)| ssid == &n.ssid)
                .map(|(_, text)| style::error(text.clone()));
            rows.push(
                style::row(("wifi-row", i), &p, expanded)
                    .child(main)
                    .when(expanded, |d| d.child(self.render_actions(n, window, cx)))
                    .children(error),
            );
        }
        style::list("wifi-list").children(rows).into_any_element()
    }
}

fn open_page(page: &'static str) {
    std::thread::spawn(move || {
        if let Err(e) = wifi::open_settings_page(page.to_owned()) {
            eprintln!("bloom: opening Wi-Fi settings failed: {e}");
        }
    });
}

impl Render for WifiPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Theme::global(cx).palette;
        let muted = p.text_muted.hsla();
        let enabled = self.enabled.unwrap_or(false);
        let can_scan = enabled && !self.scanning;
        let refresh_icon: gpui::AnyElement = if self.scanning {
            style::spinner_icon("wifi-scan-spin", IconName::RefreshCw, 14., muted)
                .into_any_element()
        } else {
            style::icon(IconName::RefreshCw, 14., muted).into_any_element()
        };
        style::panel(&p)
            .child(
                style::header()
                    .child(style::icon_button(
                        "wifi-back",
                        &p,
                        style::icon(IconName::ChevronLeft, 14., muted),
                        false,
                        |_, _, cx: &mut App| panels::show(cx, PanelId::CommandCenter),
                    ))
                    .child(style::title(t!("notch.commandCenter.wifi")))
                    .child(style::icon_button(
                        "wifi-scan",
                        &p,
                        refresh_icon,
                        !can_scan,
                        cx.listener(|this, _, _, cx| this.scan(cx)),
                    ))
                    .child(style::switch(
                        "wifi-switch",
                        &p,
                        enabled,
                        cx.listener(|this, _, _, cx| this.toggle_radio(cx)),
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(self.render_body(window, cx)),
            )
            .child(style::footer(
                "wifi-more",
                &p,
                t!("ui.wifiPanel.moreWiFiSettings"),
                |_, _, _| open_page("wifi"),
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(security: &'static str, saved: bool, connected: bool) -> WifiNetwork {
        WifiNetwork {
            ssid: "n".into(),
            signal: 80,
            security,
            connected,
            saved,
        }
    }

    #[test]
    fn decides_the_actions_like_the_web_panel() {
        assert_eq!(
            actions_for(&net("wpa2", false, false), false),
            Actions::Connect { password: true }
        );
        assert_eq!(
            actions_for(&net("wpa2", true, false), false),
            Actions::Connect { password: false }
        );
        assert_eq!(
            actions_for(&net("wpa2", true, false), true),
            Actions::Connect { password: true }
        );
        assert_eq!(
            actions_for(&net("open", false, false), false),
            Actions::Connect { password: false }
        );
        assert_eq!(
            actions_for(&net("enterprise", false, false), false),
            Actions::Windows
        );
        assert_eq!(
            actions_for(&net("enterprise", true, false), false),
            Actions::Connect { password: false }
        );
        assert_eq!(
            actions_for(&net("wpa3", false, true), false),
            Actions::Connect { password: false }
        );
    }

    #[test]
    fn signal_bars() {
        assert_eq!(signal_icon(100), IconName::Wifi);
        assert_eq!(signal_icon(60), IconName::WifiHigh);
        assert_eq!(signal_icon(30), IconName::WifiLow);
        assert_eq!(signal_icon(5), IconName::WifiZero);
    }

    #[test]
    fn unknown_error_codes_pass_through() {
        assert_eq!(error_text("weird"), "weird");
    }
}
