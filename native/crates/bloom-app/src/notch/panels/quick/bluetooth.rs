//! Bluetooth devices (`src/components/BluetoothPanel.tsx`), opened from the Command Center's
//! Bluetooth tile: the radio switch, paired devices (connect/disconnect, battery, remove,
//! "Looks like" for audio devices), and an add view that discovers nearby devices and pairs
//! them, answering PIN prompts.
use std::time::Duration;

use bloom_logic::devices::{
    device_art_for, parse_device_looks, DeviceArtKey, DeviceIdentity, DEVICE_LOOKS,
};
use gpui::{
    div, prelude::*, rems, App, Context, Entity, Focusable, FontWeight, SharedString, Task, Window,
};

use super::{device_looks_raw, save_device_look, style, watch_shown};
use crate::notch::panels::{self, PanelId};
use crate::platform::bluetooth;
use crate::platform::bus::Event;
use crate::platform::types::{BtDevice, BtNearbyDevice, BtPairingRequest};
use crate::state::theme::ColorExt;
use crate::state::{self, Theme};
use crate::t;
use crate::ui::{IconName, TextInput, TextInputEvent};
use crate::win;

/// The text of a backend error code.
pub fn error_text(code: &str) -> String {
    let key = match code {
        "not-found" => "ui.bluetoothPanel.refreshAndTryAgain",
        "unsupported" => "ui.bluetoothPanel.bloomCanConnectHeadphonesAndSpeakersOnly",
        "timeout" => "ui.bluetoothPanel.theDeviceDidnTAnswerInTime",
        "cancelled" => "ui.bluetoothPanel.pairingWasCancelled",
        "failed" => "ui.bluetoothPanel.couldnTPairWithThisDevice",
        "not-ready" => "ui.bluetoothPanel.putTheDeviceInPairingModeFirst",
        other => return other.to_owned(),
    };
    t!(key)
}

pub fn kind_icon(kind: &str) -> IconName {
    match kind {
        "audio" => IconName::Headphones,
        "phone" => IconName::Smartphone,
        "computer" => IconName::Laptop,
        "keyboard" => IconName::Keyboard,
        "mouse" => IconName::Mouse,
        "gamepad" => IconName::Gamepad2,
        "wearable" => IconName::Watch,
        _ => IconName::Bluetooth,
    }
}

/// The drawing Bloom guesses for a paired device.
pub fn guess(d: &BtDevice) -> DeviceArtKey {
    device_art_for(DeviceIdentity {
        kind: d.kind,
        form: d.form,
        name: &d.name,
    })
}

pub struct BluetoothPanel {
    shown: bool,
    enabled: Option<bool>,
    devices: Option<Vec<BtDevice>>,
    selected: Option<String>,
    busy: Option<String>,
    error: Option<(String, String)>,
    /// "Add device" mode lists nearby devices instead of paired ones.
    adding: bool,
    discovering: bool,
    nearby: Vec<BtNearbyDevice>,
    pairing: Option<String>,
    prompt: Option<BtPairingRequest>,
    pin: Entity<TextInput>,
    focus_pin: bool,
    debounce: Option<Task<()>>,
}

impl BluetoothPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let pin = cx.new(|cx| {
            let mut input = TextInput::new(t!("ui.bluetoothPanel.pinShownOnTheDevice"), cx);
            input.set_text_size(rems(11.), rems(16.), cx);
            input
        });
        cx.subscribe(&pin, |this, _, ev: &TextInputEvent, cx| match ev {
            TextInputEvent::Submit(text) if !text.is_empty() => this.answer(true, cx),
            TextInputEvent::Cancel => this.answer(false, cx),
            _ => cx.notify(),
        })
        .detach();
        let weak = cx.entity().downgrade();
        state::on_event(cx, move |ev, cx| {
            let _ = weak.update(cx, |this, cx| this.on_event(ev, cx));
        });
        watch_shown(cx, PanelId::Bluetooth, |this, shown, cx| {
            this.set_shown(shown, cx)
        });
        Self {
            shown: false,
            enabled: None,
            devices: None,
            selected: None,
            busy: None,
            error: None,
            adding: false,
            discovering: false,
            nearby: Vec::new(),
            pairing: None,
            prompt: None,
            pin,
            focus_pin: false,
            debounce: None,
        }
    }

    fn on_event(&mut self, ev: &Event, cx: &mut Context<Self>) {
        if !self.shown {
            return;
        }
        match ev {
            Event::BluetoothChanged => {
                self.debounce = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(300))
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        this.refresh(cx);
                        this.refresh_radio(cx);
                    });
                }));
            }
            Event::BluetoothNearby(list) => {
                self.nearby = list.clone();
                cx.notify();
            }
            Event::BluetoothPairingRequest(request) => {
                self.pin.update(cx, |input, cx| input.set_text("", cx));
                self.focus_pin = request.kind == "provide";
                self.prompt = Some(request.clone());
                cx.notify();
            }
            _ => {}
        }
    }

    fn set_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        self.shown = shown;
        if shown && super::dev_mock() {
            let device = |id: &str, name: &str, kind, form, connected, battery| BtDevice {
                id: id.into(),
                name: name.into(),
                kind,
                form,
                connected,
                battery,
                can_connect: kind == "audio",
            };
            self.enabled = Some(true);
            self.devices = Some(vec![
                device(
                    "a",
                    "Galaxy Buds2",
                    "audio",
                    Some("earbuds"),
                    true,
                    Some(80),
                ),
                device("b", "MX Master 3", "mouse", None, true, None),
                device("c", "Pixel 8", "phone", None, false, None),
            ]);
            self.selected = Some("a".into());
            cx.notify();
            return;
        }
        if shown {
            self.refresh_radio(cx);
            self.refresh(cx);
        } else {
            self.selected = None;
            self.error = None;
            self.adding = false;
            self.debounce = None;
            if self.pairing.is_none() {
                panels::set_pinned(cx, false);
            }
        }
        self.sync_discovery(cx);
        cx.notify();
    }

    /// Looks for pairable devices only while the add view is showing.
    fn sync_discovery(&mut self, cx: &mut Context<Self>) {
        let want = self.shown && self.adding && self.enabled == Some(true);
        if want == self.discovering {
            return;
        }
        self.discovering = want;
        if want {
            self.nearby.clear();
        }
        cx.background_executor()
            .spawn(async move {
                if let Err(e) = bluetooth::discovery(want) {
                    eprintln!("bloom: bluetooth discovery failed: {e}");
                }
            })
            .detach();
    }

    fn refresh_radio(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let on = cx
                .background_executor()
                .spawn(async { bluetooth::radio_enabled() })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Ok(on) = on {
                    this.enabled = Some(on);
                    this.sync_discovery(cx);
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
                .spawn(async { bluetooth::list_devices() })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.devices = Some(list.unwrap_or_else(|e| {
                    eprintln!("bloom: bluetooth list failed: {e}");
                    Vec::new()
                }));
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_radio(&mut self, cx: &mut Context<Self>) {
        let next = !self.enabled.unwrap_or(true);
        self.enabled = Some(next);
        self.sync_discovery(cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { bluetooth::set_radio_enabled(next) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Err(e) = result {
                    eprintln!("bloom: bluetooth toggle failed: {e}");
                    this.enabled = Some(!next);
                    this.sync_discovery(cx);
                } else if next {
                    this.refresh(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn set_adding(&mut self, adding: bool, cx: &mut Context<Self>) {
        self.adding = adding;
        self.sync_discovery(cx);
        cx.notify();
    }

    fn toggle_row(&mut self, id: &str, cx: &mut Context<Self>) {
        self.error = None;
        self.selected = if self.selected.as_deref() == Some(id) {
            None
        } else {
            Some(id.to_owned())
        };
        cx.notify();
    }

    fn set_connected(&mut self, d: &BtDevice, connected: bool, cx: &mut Context<Self>) {
        self.busy = Some(d.id.clone());
        self.error = None;
        cx.notify();
        let id = d.id.clone();
        cx.spawn(async move |this, cx| {
            let target = id.clone();
            let result = cx
                .background_executor()
                .spawn(async move { bluetooth::set_connected(target, connected) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Err(code) = result {
                    this.error = Some((id, error_text(&code)));
                }
                this.busy = None;
                this.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn remove(&mut self, d: &BtDevice, cx: &mut Context<Self>) {
        self.busy = Some(d.id.clone());
        cx.notify();
        let id = d.id.clone();
        cx.spawn(async move |this, cx| {
            let target = id.clone();
            let result = cx
                .background_executor()
                .spawn(async move { bluetooth::unpair(target) })
                .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => this.selected = None,
                    Err(code) => this.error = Some((id, error_text(&code))),
                }
                this.busy = None;
                this.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn pair(&mut self, d: &BtNearbyDevice, cx: &mut Context<Self>) {
        if self.pairing.is_some() {
            return;
        }
        self.pairing = Some(d.id.clone());
        self.prompt = None;
        self.error = None;
        panels::set_pinned(cx, true);
        cx.notify();
        let id = d.id.clone();
        cx.spawn(async move |this, cx| {
            let target = id.clone();
            let result = cx
                .background_executor()
                .spawn(async move { bluetooth::pair(target) })
                .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        this.set_adding(false, cx);
                        this.refresh(cx);
                    }
                    Err(code) => this.error = Some((id, error_text(&code))),
                }
                this.pairing = None;
                this.prompt = None;
                this.focus_pin = false;
                panels::set_pinned(cx, false);
                cx.notify();
            });
        })
        .detach();
    }

    fn answer(&mut self, accept: bool, cx: &mut Context<Self>) {
        let pin = accept.then(|| self.pin.read(cx).text().to_string());
        cx.background_executor()
            .spawn(async move { bluetooth::pairing_respond(accept, pin) })
            .detach();
        self.prompt = None;
        self.focus_pin = false;
        cx.notify();
    }

    fn status_text(&self, d: &BtDevice) -> String {
        if self.busy.as_deref() == Some(&d.id) {
            return if d.connected {
                t!("ui.bluetoothPanel.disconnecting")
            } else {
                t!("ui.bluetoothPanel.connecting")
            };
        }
        if !d.connected {
            return t!("notch.commandCenter.notConnected");
        }
        match d.battery {
            Some(level) => t!("ui.bluetoothPanel.connectedValue1", value1 = level),
            None => t!("notch.commandCenter.connected"),
        }
    }

    fn render_prompt(&self, window: &Window, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let prompt = self.prompt.as_ref()?;
        let p = Theme::global(cx).palette;
        let pin_text = |pin: &Option<String>| {
            div()
                .text_color(p.text.hsla())
                .font_weight(FontWeight::MEDIUM)
                .child(pin.clone().unwrap_or_default())
        };
        let note = || style::note(&p).flex().flex_wrap().items_baseline();
        Some(match prompt.kind {
            "display" => style::row_actions().child(
                note()
                    .child(t!("ui.bluetoothPanel.type"))
                    .child(pin_text(&prompt.pin))
                    .child(
                        div()
                            .pl(rems(3.))
                            .child(t!("ui.bluetoothPanel.onTheDeviceThenPressEnterOnIt")),
                    ),
            ),
            "confirm" => style::row_actions()
                .child(
                    note()
                        .child(t!("ui.bluetoothPanel.doesTheDeviceShow"))
                        .child(pin_text(&prompt.pin))
                        .child("?"),
                )
                .child(
                    style::button_row()
                        .child(style::button(
                            "bt-yes",
                            &p,
                            t!("ui.bluetoothPanel.yesPair"),
                            true,
                            false,
                            cx.listener(|this, _, _, cx| this.answer(true, cx)),
                        ))
                        .child(style::button(
                            "bt-no",
                            &p,
                            t!("ui.bluetoothPanel.no"),
                            false,
                            false,
                            cx.listener(|this, _, _, cx| this.answer(false, cx)),
                        )),
                ),
            _ => {
                let typed = !self.pin.read(cx).text().is_empty();
                let focused = self.pin.focus_handle(cx).is_focused(window);
                style::row_actions()
                    .child(style::input_box(&p, self.pin.clone(), focused))
                    .child(
                        style::button_row()
                            .child(style::button(
                                "bt-pin-pair",
                                &p,
                                t!("ui.bluetoothPanel.pair"),
                                true,
                                !typed,
                                cx.listener(|this, _, _, cx| this.answer(true, cx)),
                            ))
                            .child(style::button(
                                "bt-pin-cancel",
                                &p,
                                t!("common.cancel"),
                                false,
                                false,
                                cx.listener(|this, _, _, cx| this.answer(false, cx)),
                            )),
                    )
            }
        })
    }

    fn render_nearby(&self, window: &Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let p = Theme::global(cx).palette;
        let muted = p.text_muted.hsla();
        if self.nearby.is_empty() {
            return style::empty(&p)
                .child(style::spinner("bt-looking", 18., muted))
                .child(t!(
                    "ui.bluetoothPanel.lookingForDevicesMakeSureYoursIsInPairingMode"
                ))
                .into_any_element();
        }
        let mut rows = Vec::new();
        for (i, d) in self.nearby.iter().enumerate() {
            let is_pairing = self.pairing.as_deref() == Some(&d.id);
            let free = self.pairing.is_none();
            let device = d.clone();
            let main = style::row_main(("bt-near-main", i), &p, is_pairing, free)
                .when(free, |el| {
                    el.on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.pair(&device, cx)
                    }))
                })
                .child(style::row_icon(&p, kind_icon(d.kind), false))
                .child(style::row_text(
                    &p,
                    SharedString::from(d.name.clone()),
                    if is_pairing {
                        t!("ui.bluetoothPanel.pairing")
                    } else {
                        t!("ui.bluetoothPanel.clickToPair")
                    },
                ))
                .when(is_pairing, |el| {
                    el.child(style::spinner(("bt-pairing", i), 11., muted))
                });
            let prompt = (is_pairing && self.prompt.as_ref().is_some_and(|pr| pr.id == d.id))
                .then(|| self.render_prompt(window, cx))
                .flatten();
            let error = self
                .error
                .as_ref()
                .filter(|(id, _)| id == &d.id)
                .map(|(_, text)| style::error(text.clone()));
            rows.push(
                style::row(("bt-near", i), &p, is_pairing)
                    .child(main)
                    .children(prompt)
                    .children(error),
            );
        }
        style::list("bt-nearby").children(rows).into_any_element()
    }

    /// "Looks like": the drawing the connection popup uses for an audio device. A
    /// neckband or a model-coded name can't be told from headphones, so it can be picked.
    fn render_looks(&self, d: &BtDevice, cx: &mut Context<Self>) -> gpui::Div {
        let p = Theme::global(cx).palette;
        let guessed = guess(d);
        let shown = parse_device_looks(device_looks_raw(cx).as_deref())
            .get(&d.name)
            .copied()
            .unwrap_or(guessed);
        style::chips()
            .child(style::note(&p).child(t!("ui.bluetoothPanel.looksLike")))
            .children(DEVICE_LOOKS.iter().enumerate().map(|(i, look)| {
                let name = d.name.clone();
                let art = look.art;
                style::chip(
                    ("bt-look", i),
                    &p,
                    t!(look.label_key),
                    shown == art,
                    cx.listener(move |_, _, _, cx| {
                        // Picking what Bloom would guess anyway clears the pick, so a
                        // later, better guess still applies.
                        save_device_look(cx, &name, (art != guessed).then_some(art));
                        cx.notify();
                    }),
                )
            }))
    }

    fn render_devices(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let p = Theme::global(cx).palette;
        let muted = p.text_muted.hsla();
        let Some(devices) = &self.devices else {
            return style::empty(&p)
                .child(style::spinner("bt-loading", 18., muted))
                .into_any_element();
        };
        if devices.is_empty() {
            return style::empty(&p)
                .child(t!("ui.bluetoothPanel.noPairedDevices"))
                .child(style::button(
                    "bt-add-empty",
                    &p,
                    t!("ui.bluetoothPanel.addDevice"),
                    false,
                    false,
                    cx.listener(|this, _, _, cx| this.set_adding(true, cx)),
                ))
                .into_any_element();
        }
        let mut rows = Vec::new();
        for (i, d) in devices.iter().enumerate() {
            let expanded = self.selected.as_deref() == Some(&d.id);
            let busy = self.busy.as_deref() == Some(&d.id);
            let id = d.id.clone();
            let main = style::row_main(("bt-main", i), &p, expanded, true)
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.toggle_row(&id, cx)
                }))
                .child(style::row_icon(&p, kind_icon(d.kind), d.connected))
                .child(style::row_text(
                    &p,
                    SharedString::from(d.name.clone()),
                    self.status_text(d),
                ));
            let actions = expanded.then(|| {
                let connect_label: gpui::AnyElement = if busy {
                    let fg = if d.connected {
                        p.text.hsla()
                    } else {
                        crate::ui::kiri::on_accent(&p)
                    };
                    style::spinner("bt-busy", 13., fg).into_any_element()
                } else if d.connected {
                    t!("ui.bluetoothPanel.disconnect").into_any_element()
                } else {
                    t!("ui.bluetoothPanel.connect").into_any_element()
                };
                let toggle = {
                    let d = d.clone();
                    cx.listener(move |this, _, _, cx| this.set_connected(&d, !d.connected, cx))
                };
                let remove = {
                    let d = d.clone();
                    cx.listener(move |this, _, _, cx| this.remove(&d, cx))
                };
                style::row_actions()
                    .when(d.kind == "audio", |el| el.child(self.render_looks(d, cx)))
                    .when(!d.can_connect, |el| {
                        el.child(
                            style::note(&p)
                                .child(t!("ui.bluetoothPanel.connectsOnItsOwnWhenItSTurnedOnAnd")),
                        )
                    })
                    .child(
                        style::button_row()
                            .when(d.can_connect, |el| {
                                el.child(style::button(
                                    "bt-connect",
                                    &p,
                                    connect_label,
                                    !d.connected,
                                    busy,
                                    toggle,
                                ))
                            })
                            .child(style::button(
                                "bt-remove",
                                &p,
                                t!("common.remove"),
                                false,
                                busy,
                                remove,
                            )),
                    )
            });
            let error = self
                .error
                .as_ref()
                .filter(|(id, _)| id == &d.id)
                .map(|(_, text)| style::error(text.clone()));
            rows.push(
                style::row(("bt-row", i), &p, expanded)
                    .child(main)
                    .children(actions)
                    .children(error),
            );
        }
        style::list("bt-list").children(rows).into_any_element()
    }
}

impl Render for BluetoothPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.focus_pin) {
            // A "provide" prompt: take the keyboard for the PIN field.
            let handle = self.pin.focus_handle(cx);
            window.defer(cx, move |window, cx| {
                win::focus(win::hwnd_of(window));
                window.focus(&handle, cx);
            });
        }
        let p = Theme::global(cx).palette;
        let muted = p.text_muted.hsla();
        let enabled = self.enabled.unwrap_or(true);
        let adding = self.adding;
        let body = if !enabled {
            style::empty(&p)
                .child(t!("ui.bluetoothPanel.bluetoothIsOff"))
                .into_any_element()
        } else if adding {
            self.render_nearby(window, cx)
        } else {
            self.render_devices(cx)
        };
        style::panel(&p)
            .child(
                style::header()
                    .child(style::icon_button(
                        "bt-back",
                        &p,
                        style::icon(IconName::ChevronLeft, 14., muted),
                        false,
                        cx.listener(|this, _, _, cx: &mut Context<Self>| {
                            if this.adding {
                                this.set_adding(false, cx);
                            } else {
                                panels::show(cx, PanelId::CommandCenter);
                            }
                        }),
                    ))
                    .child(style::title(if adding {
                        t!("ui.bluetoothPanel.addADevice")
                    } else {
                        t!("notch.commandCenter.bluetooth")
                    }))
                    .when(!adding, |d| {
                        d.child(
                            style::icon_button(
                                "bt-add",
                                &p,
                                style::icon(IconName::Plus, 14., muted),
                                !enabled,
                                cx.listener(|this, _, _, cx| this.set_adding(true, cx)),
                            )
                            .tooltip(crate::ui::tooltip(t!("ui.bluetoothPanel.addADevice"))),
                        )
                    })
                    .child(style::switch(
                        "bt-switch",
                        &p,
                        enabled,
                        cx.listener(|this, _, _, cx| this.toggle_radio(cx)),
                    )),
            )
            .child(div().flex_1().min_h_0().flex().flex_col().child(body))
            .child(style::footer(
                "bt-more",
                &p,
                t!("ui.bluetoothPanel.moreBluetoothSettings"),
                |_, _, _: &mut App| {
                    std::thread::spawn(|| {
                        if let Err(e) = bluetooth::open_settings() {
                            eprintln!("bloom: opening Bluetooth settings failed: {e}");
                        }
                    });
                },
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_icons() {
        assert_eq!(kind_icon("audio"), IconName::Headphones);
        assert_eq!(kind_icon("gamepad"), IconName::Gamepad2);
        assert_eq!(kind_icon("other"), IconName::Bluetooth);
    }

    #[test]
    fn unknown_error_codes_pass_through() {
        assert_eq!(error_text("xyz"), "xyz");
    }
}
