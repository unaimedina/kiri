# Bloom native UI (GPUI) — architecture

`native/` is a Cargo workspace (toolchain pinned to Rust 1.100.0; gpui 0.3 needs it):

| crate | role |
| --- | --- |
| `bloom-logic` | Pure logic ported from the TypeScript frontend (theme math, messages, geometry, start menu, …). No Win32, no GPUI. |
| `bloom-platform` | Windows services ported from `src-tauri` (hooks, media, audio, settings IO, AppBars, taskbar). |
| `bloom-app` | The GPUI binary `bloom`: windows, views, state. This document covers its shared core. |

Run: `cargo run -p bloom-app` (set `BLOOM_INSTANCE=dev` to run beside an installed Bloom; see
`app`). Gates: `cargo clippy -p bloom-app --all-targets -- -D warnings`, `cargo test -p bloom-app`.

GPUI is `gpui 0.3.0` + `gpui_platform 0.3.0` with `default-features = false,
features = ["font-kit", "windows-manifest"]` (from `spikes/gpui-spike`).

## Rules for feature ports (notch, dock, overlay, settings, Start menu)

* Reach the platform only through `crate::platform::…` (today a shim, see below).
* Never call `window.activate_window()`; never `SetWindowRgn`/`SetWindowPos` from inside `render`
  (defer with `cx.spawn`). Create windows with `win::open_surface`.
* All user-visible text goes through `i18n` (`t!`), with English in `src/i18n/locales/en.json`.
* Colours come from `Theme::global(cx).palette`; reuse `ui::glass` / `ui::controls`.
* Every exit path must call `app::shutdown`/`app::cleanup` (restores the taskbar, releases AppBars).

## `platform` (temporary `platform_shim.rs`)

`main.rs` has `use platform_shim as platform;`. When bloom-platform lands: delete
`src/platform_shim.rs` and change that line to `use bloom_platform as platform;`. The shim mirrors
the agreed contract:

```rust
platform::bus::{Event, Edge, set_sink(impl Fn(Event) + Send + Sync + 'static), emit(Event)}
platform::settings::{init() -> io::Result<()>, get(&str) -> Option<String>,
                     set(&str, Option<&str>) -> Result<(), String>, all() -> BTreeMap<String, String>,
                     config_dir() -> PathBuf}
platform::windows::{Role { Notch, Dock, Overlay, Settings, Start }, register(Role, isize),
                    unregister(Role), hwnd(Role) -> Option<isize>}
// Not in the contract yet (needed by app::cleanup):
platform::lifecycle::{restore_taskbar(), release_appbars(), hide_taskbar()}
```

Shim behaviour: settings read `%APPDATA%/com.unaimedina.bloom/settings.json`, writes stay in memory
and are echoed as `SettingChanged`; the shell never hides the native taskbar.
Match on `Event` with a `_ => {}` arm (the real enum has more variants/payloads).

## `app` — lifecycle (`src/app.rs`)

```rust
pub fn run()                              // main entry: single instance → settings → GPUI
pub fn claim_single_instance() -> bool    // "BloomSingleInstance" mutex + "BloomOpenSettings" event
pub fn release_single_instance()
pub fn shutdown(cx: &mut App, restart: bool) // cleanup, remove tray, optional relaunch, cx.quit()
pub fn cleanup()                          // idempotent: release AppBars + restore taskbar
```

* Same mutex/event names as `src-tauri/src/main.rs`: native and Tauri builds are mutually
  exclusive, and a second launch makes the first emit `Event::OpenSettings`.
  `BLOOM_INSTANCE=<x>` suffixes both names (development only).
* Platform bus → GPUI: `bus::set_sink` pushes into an `async_channel`; a foreground task calls
  `state::dispatch(cx, &event)` for each event.
* `cleanup` runs on tray Quit/Restart, `on_app_quit`, console Ctrl+C/close, panic hook and after
  the GPUI loop returns.

## `tray` (`src/tray.rs`)

Win32 `Shell_NotifyIconW` on its own thread (no extra crates). Menu: Open Settings / Restart Bloom /
Quit Bloom from `dock.options.*`; left click = Open Settings; re-added on `TaskbarCreated`.

```rust
pub enum TrayCommand { OpenSettings, Restart, Quit }
pub struct TrayLabels { settings, restart, quit: String }  // TrayLabels::current()
pub fn spawn(labels: TrayLabels, tx: async_channel::Sender<TrayCommand>) -> Tray
impl Tray { fn set_labels(&self, TrayLabels); fn remove(&self) }
pub const WM_TRAY_QUIT: u32  // post to the "BloomNativeTray" window = menu → Quit (smoke tests)
```

`OpenSettings` is dispatched as `Event::OpenSettings`: the settings port subscribes with
`state::on_event`.

## `state` — GPUI globals (`src/state/`)

```rust
state::init(cx)                                    // installs Settings, Theme, Locale, EventHub
state::dispatch(cx, &Event)                        // updates globals, then calls handlers
state::on_event(cx, impl Fn(&Event, &mut App) + 'static)

Settings::global(cx) -> &Settings                  // observe: cx.observe_global::<Settings>(..)
Settings::set(key, Option<&str>) -> Result<(), String>   // via platform; global updates on echo
settings.raw(key) / get(key) (with default) / string / bool / f32_in / i64_in
settings.dock_mode() -> EdgeMode, notch_mode(), dock_edge_delay(), scale(), language(),
         theme_mode(), notch_default_panel() -> NotchPanel, module_mode(key) -> ModuleMode, …
         (one bool getter per boolean key; defaults table `settings::DEFAULTS` from SETTINGS.md)

Theme::global(cx).palette : bloom_logic::theme::Palette   // observe: cx.observe_global::<Theme>
Theme::refresh(cx), Theme::set_accent(cx, hex)            // reacts to bloom-theme-* + SystemAccentChanged
trait ColorExt for Rgba { fn hsla(self) -> Hsla; fn with_alpha(self, f32) -> Self }

Locale::global(cx).code                                    // changes on bloom-language (windows refreshed)
```

## `i18n` (`src/i18n/`)

Same catalogs as the web UI (`include_str!` of `src/i18n/locales/*.json`), same rules as
`catalog.ts`/`engine.ts`/`runtime.ts`: nested keys, `{{name}}` interpolation (unknown names kept),
plurals `_zero/_one/_few/_many/_other` chosen with each language's CLDR rules and a per-key English
fallback, translated entries validated against English (non-blank, same placeholder set).

```rust
t!("dock.options.quit");  t!("settings.about.version", version = v);
i18n::t(key) / t_args(key, &[(&str, String)]) / t_count(key, count: i64, args)
i18n::apply_language_setting(Option<&str>) -> &'static str  // resolves "system" via Windows
i18n::{set_locale, locale, resolve_language, normalize_language_setting, system_languages,
       validate_catalog, placeholders, interpolate, LOCALES, Translator}
```

## `win` — Win32 window helpers (`src/win.rs`)

```rust
SurfaceOptions::{overlay(role, PxRect), popup(role, PxRect), panel(role, PxRect)}  // presets
  fields: role, rect (physical px), transparent, topmost, non_activating, focusable, show,
          tool_window, backdrop: Backdrop { None, Mica, MicaAlt, Acrylic }
open_surface<V>(cx, SurfaceOptions, build) -> Task<Result<WindowHandle<V>>>
  // creates the GPUI window hidden, restyles to WS_POPUP (+TOOLWINDOW/NOACTIVATE/TOPMOST),
  // subclasses (MA_NOACTIVATE, DPI/display notifications), registers HWND for the role,
  // places it exactly, shows without activation if opts.show
hwnd_of(&Window) -> HWND;  hwnd_for(Role) -> Option<HWND>
place(HWND, PxRect, topmost);  place_on(HWND, &Monitor, x, y, w, h, topmost)  // logical rel. to monitor
show(HWND, visible, activate);  is_visible;  focus(HWND) -> bool  // then window.focus(&handle, cx)
set_click_through(HWND, bool)                       // WS_EX_LAYERED | WS_EX_TRANSPARENT
set_region(HWND, &[LogicalRect], scale); clear_region(HWND); region_bounds(HWND)
region_rects(&LogicalRect, scale) -> Vec<PxRect>    // rounded corners as conservative bands
set_backdrop(HWND, Backdrop)                        // DWM system backdrop + dark frame + round corners
monitors(), primary_monitor(), monitor_at(x, y), monitor_of(HWND), monitor_under_cursor()
Monitor { handle, rect, work, dpi, primary } + scale(), px(f32), top_center/bottom_center/center(w, h)
events() -> Receiver<WinEvent { DpiChanged { hwnd, dpi }, DisplayChanged }>
```

A region clips painting *and* hit-testing: keep shadows inside it, or accept them clipped. For an
edge-attached pill, extend the region rect past the screen edge by the radius so only the free
corners are rounded (see `shell::notch`). Regions must be set outside `render`
(`cx.spawn(async move |_, _| win::set_region(..)).detach()`).

## `anim` (`src/anim.rs`)

```rust
SpringConfig { stiffness, damping, mass, rest_speed, rest_delta }  // ::SNAPPY/GENTLE/STIFF, .unit()
SpringValue::new(v, cfg) .set_target(t) .snap(v) .step(dt) -> bool .value() .is_settled()
Tween::new(v, Duration, Easing) .set_target .snap .step .value      // retargets from current value
Easing::{Linear, CubicBezier(..), EASE, EASE_OUT, EASE_IN_OUT, BLOOM}
SpringRect { x, y, w, h }  .set_target(x, y, w, h) .step(dt) .value() -> (x, y, w, h)
FrameClock::tick() -> dt, idle()
```

Per frame in `render`: `let dt = clock.tick(); if anim.step(dt) { window.request_animation_frame() } else { clock.idle() }`.

## `ui` (`src/ui/`)

```rust
ui::Assets                         // AssetSource: "icons/<lucide-name>.svg" (embedded)
ui::init(cx)                       // key bindings for TextInput
ui::FONT                           // "Segoe UI Variable Text"
Icon::new(IconName::X).size(20.).color(hsla)          // tinted SVG
glass::{panel, panel_sheen, tile, edge_surface, well, track, control(el, &p, GlassState),
        control_fg, glass_shadows, vgradient, text_mix, rgba}
PillButton::new(id).label(..).icon(..).active(..).height(..).on_click(..)
RoundButton::new(id, icon).diameter(..).active(..).on_click(..)
Toggle::new(id, on).on_toggle(|new, window, cx| ..)
Segmented::new(id, labels, selected).on_select(|index, window, cx| ..)
Slider (entity: slider(cx, value)) emits SliderEvent::{Changed(f32), Committed(f32)}; set_value
TextInput (entity: TextInput::new(placeholder, cx)) emits TextInputEvent::{Changed, Submit, Cancel};
  text(), set_text(), reset(), set_placeholder(); focus via window.focus(&input.focus_handle(cx), cx)
Menu::new(id, vec![MenuEntry::item(label, on_click).icon(..).danger(), MenuEntry::Separator])
popover(position, child)          // deferred + anchored inside the current window
tooltip(text)                     // for Stateful<Div>::tooltip(..)
scroll_list(id)                   // overflow-y scroll column (no scrollbar thumb)
```

Icons: `native/scripts/gen-icons.mjs` scans `src/` for `lucide-react` imports and writes
`crates/bloom-app/assets/icons/*.svg` plus `src/ui/icon_names.rs` (`IconName`, `ICONS`). Variants
follow lucide file names (`Trash2` → `Trash`, `Music` → `EighthNotes`, `Music2` → `EighthNote`,
`BatteryWarning` → `BatteryExclamationPoint`). Re-run with
`bun native/scripts/gen-icons.mjs <path to node_modules/lucide-react>` after adding icons.

## `shell` — placeholders (`src/shell/`)

`shell::open(cx)` opens a notch (top centre, 440×140 window, 200×34 pill with the clock that springs
to 380×104 on hover) and a dock (bottom centre, 520×96 window, 360×62 glass bar with tiles), both
click-through outside their pills via regions, re-placed on DPI/display changes. The notch and dock
ports replace these modules.
