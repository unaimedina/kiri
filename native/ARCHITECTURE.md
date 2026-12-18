# Kiri native UI (GPUI) — architecture

`native/` is a Cargo workspace (toolchain pinned to Rust 1.100.0; gpui 0.3 needs it):

| crate | role |
| --- | --- |
| `kiri-logic` | Pure logic ported from the TypeScript frontend (theme math, messages, geometry, start menu, …). No Win32, no GPUI. |
| `kiri-platform` | Windows services ported from `src-tauri` (hooks, media, audio, settings IO, AppBars, taskbar). |
| `kiri-app` | The GPUI binary `kiri`: windows, views, state. This document covers its shared core. |

Run: `cargo run -p kiri-app` (or `KIRI_INSTANCE=dev cargo run -p kiri-app` for a shell-only
instance beside an installed Kiri; see `app`). Gates: `cargo clippy -p kiri-app --all-targets -- -D warnings`, `cargo test -p kiri-app`.

GPUI is `gpui 0.3.0` + `gpui_platform 0.3.0` with `default-features = false,
features = ["font-kit", "windows-manifest"]`.

## Rules for feature ports (notch, dock, overlay, settings, Start menu)

* Reach the platform only through `crate::platform::…` (`kiri_platform`).
* Never call `window.activate_window()`; never `SetWindowRgn`/`SetWindowPos` from inside `render`
  (defer with `cx.spawn`). Create windows with `win::open_surface`.
* All user-visible text goes through `i18n` (`t!`), with English in `src/i18n/locales/en.json`.
* Colours come from `Theme::global(cx).palette`; reuse `ui::glass` / `ui::controls`.
* Shape, material, type and motion come from `ui::kiri` and `anim::motion` (see `ui`).
* Every exit path must call `app::shutdown`/`app::cleanup` (restores the taskbar, releases AppBars).

## `platform` = `kiri_platform`

`main.rs` has `use kiri_platform as platform;`; always go through `crate::platform::…`. Reuse it
instead of duplicating Win32 code: `windows::{register, handle, set_click_through,
set_window_region (physical IntRects), clear_window_region, set_backdrop, set_rounded_corners,
window_rect, scale_factor}`, `monitor::{active_monitor, available_monitors, monitor_from_point, cursor_position}`,
`appbar::{place_notch_window, place_dock_bottom, …}`, `shell::{init_dock, update_dock_rect,
update_notch_rect, set_notch_hovered, set_menu_open, …}`, `settings`, `bus`, `app_tray`,
`accent`. Match on `bus::Event` with a `_ => {}` arm.

## `app` — lifecycle (`src/app.rs`)

```rust
pub fn run()                               // main entry (order below)
pub fn shutdown(cx: &mut App, restart: bool) // lifecycle::restart() or cleanup(), then cx.quit()
pub fn cleanup()                           // idempotent: lifecycle::shutdown() + app_tray::stop()
pub fn dev_instance() -> Option<&'static str>
```

Order: `lifecycle::run_special_process()` → `lifecycle::init()` (single instance with the same
`KiriSingleInstance`/`KiriOpenSettings` names as Tauri; false = exit) → panic hook (cleanup) →
`bus::set_sink` into an `async_channel` drained on the GPUI thread by `state::dispatch` → GPUI:
`ui::init`, `state::init`, `app_tray::start(32x32.png)` → `shell::open` → once the notch/dock HWNDs
are registered `lifecycle::start_services()`. `Event::QuitRequested`/`RestartRequested` (tray menu)
call `shutdown`; `kiri-language` changes update the tray language; `Event::OpenSettings` is left to
the settings port (`state::on_event`). `cleanup` also runs from `on_app_quit` and after the GPUI
loop returns.

Crash recovery (`platform::watchdog`): `lifecycle::init` restores a taskbar left hidden by a
previous session (crash marker `taskbar_hidden.flag`, which records the user's auto-hide state,
the taskbar rectangles and the owning pid) and starts one watchdog per Kiri: `kiri.exe
--taskbar-watchdog <pid> <marker>`, launched through a `--taskbar-watchdog-launch` process
that exits at once, so it is outside Kiri's process tree (Task Manager "End task"/"End process
tree" leave it alone) and outside Kiri's job when the job allows breakaway. It only waits on
Kiri and the event `Local\KiriTaskbarWatchdogStop-<pid>`. A clean exit (`shell::prepare_exit`)
sets the event once the marker is gone and the watchdog exits; if Kiri dies without it, the
watchdog shows every taskbar, puts back the saved auto-hide state and placement and the volume
flyout, while the marker still names that Kiri (never over a restarted one). Its decisions are
pure functions with tests (`watchdog::plan_after_wake`).

Development: `KIRI_INSTANCE=<x>` = shell-only instance: own mutex `KiriSingleInstance-<x>`,
`settings::init` only (no `lifecycle::init`, services, tray, AppBars or taskbar changes). Setting the
named event `KiriQuit-<x>` emits `QuitRequested` (used by smoke tests).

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

Theme::global(cx).palette : kiri_logic::theme::Palette   // observe: cx.observe_global::<Theme>
Theme::refresh(cx), Theme::set_accent(cx, hex)            // reacts to kiri-theme-* + SystemAccentChanged
// palette = kiri_logic::theme::ThemeValues::from_cache(settings).palette(accent)
trait ColorExt for Rgba { fn hsla(self) -> Hsla; fn with_alpha(self, f32) -> Self }

Locale::global(cx).code                                    // changes on kiri-language (windows refreshed)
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

## `win` — GPUI-specific window helpers (`src/win.rs`)

Generic Win32 lives in `platform::windows`/`monitor`; `win` only adds what GPUI needs.

```rust
SurfaceOptions::{overlay(role, IntRect), popup(role, IntRect), panel(role, IntRect)}  // presets
  fields: role, rect (physical px), transparent, topmost, non_activating, focusable, show,
          tool_window, backdrop: platform::windows::Backdrop
open_surface<V>(cx, SurfaceOptions, build) -> Task<Result<WindowHandle<V>>>
  // GPUI window (PopUp, transparent/Mica, no frame throttling) → WS_POPUP restyle,
  // TOOLWINDOW/NOACTIVATE/TOPMOST, subclass (MA_NOACTIVATE + WM_DPICHANGED), backdrop,
  // platform::windows::register(role), exact SetWindowPos, show without activation
hwnd_of(&Window) -> HWND; make_popup_style(HWND); style_surface(HWND, &SurfaceOptions)
place(HWND, IntRect, topmost); show(HWND, visible, activate); focus(HWND) -> bool
  // focus: ShowWindow + SetForegroundWindow, then window.focus(&handle, cx)
LogicalRect { x, y, w, h, radius }   // logical, window-relative
region_rects(&LogicalRect, scale) -> Vec<IntRect>   // rounded corners as conservative bands
set_region(HWND, &[LogicalRect], scale)            // → platform::windows::set_window_region
to_px(&Monitor, f32), top_center/bottom_center/center(&Monitor, w, h) -> IntRect
events() -> Receiver<WinEvent::DpiChanged { hwnd, dpi }>
```

Surfaces that start visible are created shown (a GPUI window created hidden keeps a stale
CW_USEDEFAULT viewport even after `SetWindowPos`); hidden popups must be placed before showing and
should re-check `window.viewport_size()`. A region clips painting *and* hit-testing (and makes the
window layered): keep shadows inside it. For an edge-attached pill, extend the region past the
screen edge by the radius so only the free corners are rounded (see `shell::notch`). Never set
regions from inside `render`: `cx.spawn(async move |_, _| win::set_region(..)).detach()`.

## `anim` (`src/anim.rs`)

```rust
SpringConfig { stiffness, damping, mass, rest_speed, rest_delta }  // ::SNAPPY/GENTLE/STIFF, .unit()
SpringValue::new(v, cfg) .set_target(t) .snap(v) .step(dt) -> bool .value() .is_settled()
Tween::new(v, Duration, Easing) .set_target .snap .step .value      // retargets from current value
Easing::{Linear, CubicBezier(..), EASE, EASE_OUT, EASE_IN_OUT, KIRI}
motion::{EASE (= KIRI), FEEDBACK 150 ms, MENU 200 ms, ENTER 320 ms, RISE, SETTLE, SETTLE_FAST}
SpringRect { x, y, w, h }  .set_target(x, y, w, h) .step(dt) .value() -> (x, y, w, h)
FrameClock::tick() -> dt, idle()
```

Motion rules: one curve (`Easing::KIRI`), the three `motion` durations, springs critically
damped (`SpringConfig::is_critically_damped`; a test keeps the presets so). Motion explains where
something comes from; nothing bounces, loops or wobbles for decoration.

Per frame in `render`: `let dt = clock.tick(); if anim.step(dt) { window.request_animation_frame() } else { clock.idle() }`.

## `ui` (`src/ui/`)

```rust
ui::Assets                         // AssetSource: "icons/<lucide-name>.svg" (embedded)
ui::init(cx)                       // key bindings for TextInput
ui::FONT                           // "Segoe UI Variable Text"; kiri::FONT_DISPLAY from 20 px
kiri::{R_SCREEN 14, R_INSET 8, R_CONTROL 6, R_TAB 4}   // radius family from the mark
kiri::{HAIRLINE, FILL_REST, FILL_HOVER, FILL_SELECTED, TEXT_CAPTION..TEXT_DISPLAY}
kiri::floating(&p, radius)         // the floating material (bg_expanded + hairline + shadow)
kiri::shadow(&p, Elevation::{Flat, Edge, Floating}, away)
kiri::tab_corners(el, Edge, r)     // round only the free corners of an edge-attached tab
kiri::edge_tab(&p, Edge, length)   // the selection marker: accent tab hanging from an edge
Glyph::new(GlyphName::X).size(16.) // ui::glyphs: Kiri glyphs on lucide's grid (media, CC tiles)
Icon::new(IconName::X).size(20.).color(hsla)          // tinted SVG
glass::{panel, tile, edge_surface, well, track, control(el, &p, GlassState),
        control_fg, glass_shadows, vgradient, text_mix, rgba}
PillButton::new(id).label(..).icon(..).active(..).height(..).on_click(..)
RoundButton::new(id, icon).diameter(..).active(..).on_click(..)
Toggle::new(id, on).on_toggle(|new, window, cx| ..)
Segmented::new(id, labels, selected).on_select(|index, window, cx| ..)
Slider (entity: slider(cx, value)) emits SliderEvent::{Changed(f32), Committed(f32)}; set_value
TextInput (entity: TextInput::new(placeholder, cx)) emits TextInputEvent::{Changed, Submit, Cancel};
  text(), set_text(), reset(), set_placeholder(); focus via window.focus(&input.focus_handle(cx), cx)
  set_masked(bool) (password bullets, no copy/cut), set_text_size(size, line_height) (rems in the notch)
Menu::new(id, vec![MenuEntry::item(label, on_click).icon(..).danger(), MenuEntry::Separator])
popover(position, child)          // deferred + anchored inside the current window
tooltip(text)                     // for Stateful<Div>::tooltip(..)
scroll_list(id)                   // overflow-y scroll column (no scrollbar thumb)
Select::new(id, vec![SelectOption::new(value, label).disabled(..)], selected)
  .min_width(..).disabled(..).on_change(|value: &str, window, cx| ..)   // ui/select.rs, dropdown
Stepper::new(id, value_text).can_decrement(..).can_increment(..).titles(dec, inc)
  .on_decrement(..).on_increment(..)                                   // ui/stepper.rs, "— value +"
ColorPicker::new(id, hex).on_change(|hex: &str, window, cx| ..)        // ui/color_picker.rs, swatch
  + preset grid popover; color_picker::parse_hex(&str) -> Option<String>
```

Icons: `native/scripts/gen-icons.mjs` scans `src/` for `lucide-react` imports and writes
`crates/kiri-app/assets/icons/*.svg` plus `src/ui/icon_names.rs` (`IconName`, `ICONS`). Variants
follow lucide file names (`Trash2` → `Trash`, `Music` → `EighthNotes`, `Music2` → `EighthNote`,
`BatteryWarning` → `BatteryExclamationPoint`). Re-run with
`bun native/scripts/gen-icons.mjs <path to node_modules/lucide-react>` after adding icons.

## `settings_window` (`src/settings_window/`)

Native port of the web Settings window. `settings_window::init(cx)` (called from `app::run`)
opens it on `Event::OpenSettings`; `settings_window::open(cx)` focuses an existing window instead
of opening a second one. Closing destroys it (no hidden instance). In dev mode
`KIRI_OPEN_SETTINGS=1` opens it at startup. Start-menu icon thumbnails used by the Dock tab and
About header are embedded from `crates/kiri-app/assets/start-icons/*.png` (96 px copies of
`public/*.png`). The feature preview is a static glass mock; the web UI's animated scenes are not
ported.

## Updates (`kiri-platform/src/updater.rs`)

* **Check** (`updater::check(force)`): `GET https://api.github.com/repos/unaimedina/kiri/releases?per_page=10`
  (unauthenticated, `User-Agent: Kiri/<version>`, 60 s connect/read budget). `updater/github.rs`
  picks the highest-SemVer non-draft `kiri-v<x.y.z>` release that has both the package this
  install updates with (see *Install kind*) and its `.sha256`, newer than `CURRENT_VERSION`. Prereleases are
  offered while the running version is below 1.0.0 or is itself a pre-release; a stable 1.x only
  follows releases not marked as prerelease. Results are cached for a day in `update-state.json`
  and emitted as `Event::UpdateAvailable` (notch badge, About tab). Offline, HTTP errors and the
  403/429 rate limit are logged (`diagnostics`) and returned as `Err`. Debug builds skip the
  automatic check; a forced check (About → Check for updates) always runs.
* **Install kind** (`install.rs`): the MSI (`installer/kiri.wxs`) installs per user into
  `%LOCALAPPDATA%\Programs\Kiri` and records the folder as `HKCU\Software\Kiri\InstallDir`.
  `install::kind_of(exe, install_dir)` (pure) says `Msi` only for an exe directly in that folder,
  `Portable` otherwise; `github::Package::for_install` maps it to the asset updates use
  (`kiri-<x.y.z>-x64.msi` or `kiri-<x.y.z>-windows-x64.zip`, each with a `.sha256`), and
  `select_release(releases, current, package)` skips releases without that package.
* **Install, MSI** (`updater::install()` for an MSI install): downloads and verifies the MSI into
  `%TEMP%/kiri-update-<version>/`, copies the running exe there as `kiri-update-helper.exe`,
  records the attempt, starts `kiri-update-helper.exe --apply-msi <msi> <log> <exe>` and emits
  `Installing` and `Event::QuitRequested` (normal shutdown: taskbar restored, watchdog stopped).
  The helper runs `msiexec /i <msi> /qb! /norestart /l*v <log>` (retrying while another install
  runs, error 1618), whose major upgrade replaces the installed version, then starts `<exe>`
  (the new version, or the old one if the install failed; a failed install's log is copied to
  `%LOCALAPPDATA%\com.unaimedina.kiri\update-install.log`). The next start deletes the
  `kiri-update-*` folders (`remove_previous_version`).
* **Installer helpers** (`install::run_from_args`, before anything else starts): the MSI runs the
  installed `kiri.exe --quit` before `InstallValidate` on upgrades and repairs, and
  `kiri.exe --before-uninstall` on a real uninstall (not the one inside an upgrade). `--quit`
  signals the `KiriQuit` event (`instance.rs`; Kiri emits `QuitRequested`), waits up to 20 s for
  the `KiriSingleInstance` mutex, then up to 10 s for every other process of that exe (the taskbar
  watchdog exits by itself after a clean quit). If Kiri hangs, only the process named in the crash
  marker is ended first, so its watchdog restores the taskbar; anything still running is ended
  after that, and `taskbar::restore_if_orphaned` restores the taskbar if a marker of a dead Kiri
  remains. `--before-uninstall` also removes the "Start with Windows" values
  (`autostart::remove`). Settings and diagnostics are never removed.
* **Install, portable** (`updater::install()` for a portable copy): downloads the zip to `%TEMP%/kiri-update-<version>/` with
  `AutoUpdateStatus::Downloading(%)`, rejects it unless its SHA-256 matches the `.sha256` asset,
  extracts `kiri.exe` to `kiri.exe.new` next to the running exe, records the attempt, renames the
  running exe to `kiri.exe.old` (Windows allows renaming a running image, not overwriting it) and
  moves the new one into place, putting the old one back if that fails. It then emits
  `Installing` and `Event::RestartRequested`, so `app::shutdown(cx, true)` restores the taskbar,
  releases the AppBars and `shell::relaunch` starts the new exe; if that spawn fails the previous
  exe is restored and started instead. On failure `install` emits `Done` and returns `Err`.
* **Startup**: `lifecycle::init` runs `run_startup_check` (check; auto-install only with
  `kiri-auto-update`, outside onboarding, once the release is 24 h old and not attempted in the
  last 24 h) and `remove_previous_version`, which deletes a leftover `kiri.exe.old`/`.new`,
  retrying while the previous process exits.
* **Release notes**: `github::select_release` fills the result's `body` with the notes of every
  non-draft release after the running version up to the offered one (`notes_between`, newest
  first; several versions each go under a `## Kiri <x.y.z>` heading). They are cached with the
  check in `update-state.json` (`notes`). `kiri_logic::release_notes` parses the subset the
  changelog writes (`#` headings, `##` = version heading, `-`/`*` bullets with wrapped lines,
  paragraphs, `**bold**`, `` `code` ``, link text) into blocks; `ui::release_notes::view` draws
  them for the notch card and About (Release notes, a disclosure under the update row).
* **Update card** (`updater::notice()`, `Event::UpdateNotice`, notch `KiriMode::Update`): after
  the startup check finds an update the notch expands into "Kiri x.y.z is available" with the
  notes (scrolling past 240 px), *Install and restart* (the regular `install`, progress on the
  card and the splash), *Later* and *View on GitHub*. *Later* records `dismissed_version`/
  `dismissed_at`: that version's card stays away for 24 h, a newer version shows at once. No card
  during onboarding. When startup auto-installs (`kiri-auto-update`) there is no card: the
  splash shows the progress and the next start shows the notes as "What's new"; if the
  auto-install fails, the card is offered instead.
* **What's new**: `install` records `installed_from` and `installed_notes` with the attempt. On
  the first start whose version equals `attempted_version` (and is not `whats_new_shown`),
  startup offers a one-time "What's new in Kiri x.y.z" card (*Got it*, *View on GitHub*) and
  records `whats_new_shown`. Notes missing from the state (installed by an older Kiri) are
  fetched: every release after `installed_from` (else the `app_version` of the last check) up
  to the running one. Release builds only.
* **Demo**: debug builds and `KIRI_INSTANCE`s honour `KIRI_UPDATE_DEMO=1` (or `available`), which
  offers a fake next-minor update with sample notes 2.5 s after the notch starts (also shown in
  About), and `KIRI_UPDATE_DEMO=whats-new` for the "What's new" card. Nothing is fetched or
  written; *Install and restart* plays the download progress and then fails on purpose.

## `shell` (`src/shell/`)

`shell::open(cx, services)` opens the notch (`crate::notch`) and the placeholder dock (bottom
centre, 520×96 window, 360×62 glass bar with tiles, click-through outside its pill via a region,
reporting its rect with `platform::shell::update_dock_rect`). Both are re-placed on DPI,
`DisplayChanged` and `ActiveMonitorChanged`. The dock does not call `shell::init_dock` yet: that
hand-over belongs to the dock port.

## `notch` (`src/notch/`)

Port of the `main` window (src/App.tsx). The window spans the active monitor's top edge
(`appbar::NOTCH_WINDOW_HEIGHT` × `kiri-scale`, `notch::placement`); `kiri-notch-mode` goes
through `shell::change_notch_mode` (a dev instance only places the window). A region cut from
the pill's target box (`kiri_logic::window_region`, held 700 ms while shrinking) keeps the rest
click-through; the pill rect goes to `shell::update_notch_rect` / `set_notch_visible`, hover to
`set_notch_hovered`. `rems(n)` is CSS px × `kiri-scale` (the rem size is the scale).

Shared pieces other ports may use: `notch::media::MediaState` (global: last `MediaInfo`, decoded
artwork, its average colour, visualizer bands), `notch::alerts::device_art_image` (cached
device-art SVGs), `notch::roll::RollText` (rolling digits), `notch::weather` (fetch/cache).
A development instance (`KIRI_INSTANCE`) never writes settings or caches
(`notch::may_write_settings`).

### Notch panels

Panels (WP4–6) plug into the notch through `notch::panels`; the notch owns the pill, its
morph, the header row (clock, arrows, status widgets) and the hover/wheel/tab logic, and lays a
panel's view out under the header. Until a panel is registered its slot shows its title.

- `PanelId` — `Music`, `Calendar`, `CommandCenter`, `System`, `Devices`, `Wifi`, `Bluetooth`,
  `Tray`, `Shelf`. Tabs (wheel, arrows) are Calendar, Command Center, System, Devices and Music
  (when media is present), filtered by their `kiri-*` switches; the rest are sub-views.
- `register_panel(cx, id, view, size)` / `unregister_panel(cx, id)` — `view: impl Into<AnyView>`;
  `size: Option<SizeFn>` returns the open pill's `(width, height)` in CSS px (`Rc<dyn Fn(&App)
  -> (f32, f32)>`, read every frame; `None` keeps the TSX default, e.g. Command Center
  395×(226|256), Calendar 480×(112 + rows×30), System 360×236). The view fills the pill below
  the 36 px header; it should call `cx.notify()` itself and `panels::refresh(cx)` when its size
  changes.
- `open(cx, id)` expands the notch on a panel; `show(cx, id)` switches the open notch (back
  buttons); `close(cx)`; `is_open(cx)`.
- `set_pinned(cx, bool)` keeps the notch open while a view takes typed input (hover release
  is deferred until unpinned). `peek(cx, ms)` shows the notch in peek mode.
- `set_clock_override(cx, Some(ClockOverride { view }))` replaces the header clock (agents).
  `set_live_activity(cx, Some(LiveActivity { view, size }))` takes over the collapsed pill
  (its own size; hover no longer expands it).
- `set_bubble(cx, Bubble { id, side, width, view, on_click })` / `remove_bubble(cx, id)` — 30 px
  tall bubbles beside the collapsed pill (shelf/agents on the left, music on the right); they
  join the window region automatically.

#### Wi-Fi, Bluetooth, Connected devices, System (`notch::panels::quick`)

Registered by `quick::init` (called from `app::run`). A panel learns it is on screen through
`quick::watch_shown` (observes the notch's mode), standing in for the React mount: lists load,
scans, Bluetooth discovery and the System panel's 1 s sampling run only while it shows; the
Connected devices snapshot lives while `kiri-notch-devices-enabled` is on (events + 60 s), and
sizes the notch to its measured list (150–300 px). Device drawings are rasterized in colour with
resvg by `quick::art::device_art` (cached per drawing, palette and pixel size) in the end state of
their connect animation; the earbud cases come from `kiri_logic::devices::case_markup` (port of
`caseArt.ts`). "Looks like" picks go to `kiri-device-looks` (in memory for a dev instance).
The Command Center's tray button opens **Background apps** (`quick::background`,
`PanelId::Tray`): one tile per running app with a notification-area icon
(`platform::tray::get_tray_apps`, every 3 s while shown); click activates the tray icon and,
once the app came forward, closes the notch; right click opens its native menu (the notch stays
pinned during both). `tray::interact` passes Kiri's foreground right on (`ASFW_ANY`) and, after
a click, raises what the app opened or restores its hidden main window if it ignored the click.
`tray::open_tray_app` (tile clicks, the dock's tray-only items and its hidden-tray popup) falls
back to the app's main window, or starting it, when no tray icon can be identified. Icons reuse the Start menu's
`start::icons::IconCache`.
Development: `KIRI_DEV_PANEL=wifi|bluetooth|devices|system|tray` opens and pins that panel (tabs
switched on in memory only) and starts the read-only device watchers; `KIRI_DEV_MOCK=1` gives
Wi-Fi/Bluetooth sample lists.

### WP4 panels (`notch/panels/{now_playing,controls,calendar}`)

Registered by `panels::register_builtin` (deferred from `Notch::new`). `controls::levels` is the
shared volume/brightness model (throttled writes, echo grace); `controls::track::hit_area` is the
drag layer of the notch's range inputs. Now Playing bakes its ambience glow per track on the CPU
(`now_playing::ambience`). The timer (`calendar::timer`) is a global entity that sets the header
clock override while set, persists `kiri-timer-last-duration` (not in dev) and plays a
synthesized WAV chime via `PlaySoundW`. Non-lucide icons are Kiri glyphs on lucide's grid,
served by `ui::glyphs` (`kiri-glyphs/*.svg`). Dev: `KIRI_NOTCH_DEMO=music|music-compact|
music-classic|controls|calendar|timer` with `KIRI_INSTANCE` opens a panel with fake data.

- `set_drag_outline(cx, bool)` draws the dashed drag-hover outline around the pill; `mode(cx)`,
  `opening_panel(cx)` and `release_hover(cx)` expose the notch's view, the panel a click opens
  and the hover release (`releaseNotchHover`).

Implemented slots:

- `panels::shelf` (Shelf panel + `"shelf"` bubble): replaces GPUI's OLE drop target on the notch
  window with `platform::shelf::register_drop_target` (files *and* text); `ShelfDragEnter` opens
  the shelf and `ShelfDragLeave` restores the previous view; drops add items (max 10, newest
  first), previews come from `shelf_preview` on the background executor, drag-out runs
  `shelf::start_file_drag` from a task (its modal loop must not run inside an entity update).
  Items persist in `shelf.json` (config dir; a dev instance uses `%TEMP%\kiri-shelf-<x>.json`)
  when `kiri-shelf-persist` is on; missing files are pruned at startup.
- `panels::agents` (live activity + `"agents"` bubble): `Event::AgentAlert` →
  `kiri_logic::agent_alerts` reducer; presented unless `agent_alerts::quiet()`, hidden while the
  notch is open or shows an announcement, device alert or the shelf. Logos are rasterized from
  `public/agents/*.svg` with resvg (`agents::logos`, cached per size and rotation step).
- Dev instances: `KIRI_SHELF_DEMO=<path>|<path>` (or `text:<text>`) replays a drop,
  `KIRI_AGENT_DEMO=1` replays a few agent sessions.
