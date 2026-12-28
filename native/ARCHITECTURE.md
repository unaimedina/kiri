# Kiri native UI (Rune) — architecture

`native/` is a Cargo workspace (toolchain pinned to Rust 1.100.0 in `rust-toolchain.toml`):

| crate | role |
| --- | --- |
| `kiri-logic` | Pure logic (theme math, messages, geometry, dock layout, start menu, …). No Win32, no UI toolkit, no I/O. |
| `kiri-platform` | Windows services (hooks, media, audio, settings IO, AppBars, taskbar, updater). No UI toolkit. |
| `kiri-app` | The Rune binary `kiri`: windows, views, state. This document covers it. |

Run: `cargo run -p kiri-app` (or `KIRI_INSTANCE=dev cargo run -p kiri-app` for a shell-only
instance beside an installed Kiri; see *Development switches*). Gates, from `native/`:
`cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`,
`cargo test --workspace --locked`.

Rune is a git dependency pinned to one revision in `crates/kiri-app/Cargo.toml`
(`https://github.com/anomalyco/rune`, rev `4d5785f0607c00647135c5f840460b290db25739`, default
features). It is pre-1.0: expect API changes when the rev moves. `crates/kiri-app/build.rs`
links the binary with a 16 MiB main-thread stack (`/STACK:16777216`; Rune's deep frames
overflow the default 1 MiB in debug builds) and embeds `kiri.manifest` (per-monitor-v2 DPI
awareness, common controls v6 for rfd's dialogs and the tray menu, `asInvoker`).

## Rules for feature code (notch, dock, overlay, Start, Run, settings, onboarding)

* Reach the platform only through `crate::platform::…` (`kiri_platform`).
* `view` is pure: no IO, no Win32, no `win::*` calls. Place, show, clip and focus windows from
  handlers, `poll`, `on_event` or `app::update`. Create windows with `win::Surface`.
* All user-visible text goes through `i18n` (`t!`), with English in `src/i18n/locales/en.json`.
* Colours come from the palette (`s.theme.palette`, `s.palette()`); reuse `ui::glass` /
  `ui::controls`. Shape, material, type and motion come from `ui::kiri` and `anim::motion`.
* Every exit path goes through `app::shutdown` or Rune's quit hooks, which call
  `app::cleanup` (restores the taskbar, releases AppBars). Never call `std::process::exit`
  from a feature.
* Development instances (`app::dev_instance().is_some()`) never write the shared config
  folder (`notch::may_write_settings()`, `dock::read_only()`).

## `platform` = `kiri_platform`

`main.rs` has `use kiri_platform as platform;`; always go through `crate::platform::…`. Reuse it
instead of duplicating Win32 code: `windows` (the window registry: `register`, `unregister`,
`hwnd`, `handle`, `set_click_through`, `set_window_region` (physical `IntRect`s),
`clear_window_region`, `set_mica`, `round_corners`, `scale_factor`),
`monitor::{active_monitor, primary_monitor, monitor_from_point, cursor_position}`,
`appbar`, `memory::trim`, `shell::{init_dock, toggle_dock, change_dock_mode, sync_appbar, set_dock_bar_rect,
change_notch_mode, update_notch_rect, set_notch_visible, set_notch_hovered, prepare_exit,
relaunch, …}`, `settings`, `bus`, `app_tray`, `accent`. Match on `bus::Event` with a `_ => {}` arm.

## `app` — lifecycle (`src/app.rs`)

```rust
pub fn run()                                  // main entry (order below)
pub fn shutdown(tx: &mut Tx, restart: bool)   // lifecycle::restart() or cleanup(), then tx.quit()
pub fn cleanup()                              // idempotent: lifecycle::shutdown() + app_tray::stop()
pub fn dev_instance() -> Option<&'static str> // KIRI_INSTANCE
pub fn handle() -> Option<&'static AppHandle<Shell>>
pub fn update(f: impl FnOnce(&mut Shell, &mut Tx) + Send + 'static)   // from any thread
pub fn spawn<T>(name, work: impl FnOnce() -> T, done: impl FnOnce(&mut Shell, T, &mut Tx))
pub fn trim_when_idle()                       // working-set trim once the UI rests (below)
```

Memory: at rest almost all of Kiri's private working set is pages touched once (the GPU
driver's start-up allocations and shader compilation, freed heap, hidden windows); the resting
shell touches ~5 MiB. `trim_when_idle` calls `platform::memory::trim`
(`SetProcessWorkingSetSize(-1, -1)`) 20 s after startup and after Start, Run, Settings, the
onboarding tour, the open notch or a dock popup closed, once none of them is open and the
splash is done (each call restarts the wait). Commit is unchanged; the pages come back on use
(Start's first open after a trim measured ~10 ms slower). Windows are cheap once the GPU device
exists (a hidden HUD ~1.5 MiB, Start or the dock popup ~1 MiB), so they stay pre-created.

Order: `lifecycle::run_special_process()` → `lifecycle::init()` (single instance, with the names
`KiriSingleInstance`/`KiriOpenSettings` in every version; false = exit) → panic hook (cleanup) →
the windowless `rune::App<Shell>` (`keep_running`; `on_quit`, `on_quit_request` (logoff,
`WM_ENDSESSION`) and `on_panic` all call `cleanup`) → `bus::set_sink` into a channel drained by
a `kiri-bus` thread that calls `AppHandle::update(|s, tx| state::dispatch(s, &ev, tx))` →
`app_tray::start(32x32.png)` → `startup` (queued on the UI thread) → `app.run()` → `cleanup()`.

`startup` runs, in order: `settings_window::init`, `shell::open` (notch + dock; services start
once both HWNDs are registered), `notch::init`, `overlay::init`, `shortcuts::init`,
`start::init`, `run_dialog::init`, `onboarding::init`.

`app::on_event` handles `Event::QuitRequested`/`RestartRequested` (tray menu, updater,
`KiriQuit`) with `shutdown`, and `kiri-language` changes update the tray language. A restart in
production goes through `lifecycle::restart()` (restore the taskbar, release the AppBars,
`shell::relaunch`).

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

A development instance (`KIRI_INSTANCE=<x>`) is shell-only: its own mutex
`KiriSingleInstance-<x>`, `settings::init` only (no `lifecycle::init`, services, tray, AppBars
or taskbar changes). Setting the named event `KiriQuit-<x>` emits `QuitRequested` (used by
smoke tests).

## `state` — `Shell` and dispatch (`src/state/`)

One state, `Shell`, is shared by every window (`rune::SharedWindowSpec<Shell>`):

```rust
pub struct Shell {
    pub settings: Settings,      // typed kiri-* settings
    pub theme: Theme,            // theme.palette, theme.accent
    pub locale: &'static str,    // one of i18n::LOCALES
    pub shell: ShellState,  pub notch: NotchState,  pub dock: DockState,
    pub overlay: OverlayState,  pub start: StartState,  pub run: RunState,
    pub settings_win: SettingsWindowState,  pub onboarding: OnboardingState,
    pub shortcuts: ShortcutsState,
}
Shell::load()                                     // after platform::settings::init
s.palette() -> &Palette

state::dispatch(s, &Event, tx)   // applies SettingChanged (settings, theme, language) and
                                 // SystemAccentChanged, then calls app, shell, notch, dock,
                                 // overlay, start, run_dialog, settings_window, onboarding,
                                 // shortcuts ::on_event in that order

Settings::set(key, Option<&str>) -> Result<(), String>   // via platform; Shell updates on the echo
settings.raw(key) / get(key) (with default) / string / bool / f32_in / i64_in / apply
settings.dock_mode() -> EdgeMode, notch_mode(), dock_edge_delay(),
         dock_icon_size(), dock_extras_position(), scale(), language(), theme_mode(),
         notch_default_panel() -> NotchPanel, module_mode(key) -> ModuleMode, …
         (one bool getter per boolean key; defaults table `settings::DEFAULTS` from SETTINGS.md)

Theme::from_settings, refresh(&settings), set_accent(&settings, hex), is_theme_key(key)
// palette = kiri_logic::theme::ThemeValues::from_cache(..).palette(accent)
use crate::state::ColorExt;  p.text.color(), p.accent.with_alpha(0.2).color()
state::theme::rgba(r, g, b, a)                    // literal semantic colours
```

## Feature conventions

Each feature owns one `Shell` field and a module with, as needed:

* `pub fn view(s: &Shell, cx: &mut Cx<Shell>) -> El` — pure.
* `pub fn on_event(s: &mut Shell, ev: &Event, tx: &mut Tx)` — bus events (from `dispatch`).
* `pub fn poll(s: &mut Shell, now: f64, tx: &mut Tx) -> bool` — per window (`Surface::poll`);
  return true when state the views read changed. Schedule timers with `tx.wake_after(..)`
  rather than polling every frame.
* `pub fn init(s: &mut Shell, tx: &mut Tx)` once at startup, `open(..)` to create its windows.

Handlers name the state type: `.on_press(|s: &mut Shell, tx: &mut Tx| ..)`. Background work:
`app::spawn("name", move || blocking_work(), |s, result, tx| ..)` runs the work on its own
thread and `done` on the UI thread; from any thread, `app::update(|s, tx| ..)`. Capture owned
data only (the closures are `Send`).

## `i18n` (`src/i18n/`)

The catalogs in the root `src/i18n/locales/*.json` (`include_str!`), with i18next's rules: nested keys, `{{name}}` interpolation (unknown names kept),
plurals `_zero/_one/_few/_many/_other` chosen with each language's CLDR rules and a per-key English
fallback, translated entries validated against English (non-blank, same placeholder set).

```rust
t!("dock.options.quit");  t!("settings.about.version", version = v);
i18n::t(key) / t_args(key, &[(&str, String)]) / t_count(key, count: i64, args)
i18n::apply_language_setting(Option<&str>) -> &'static str  // resolves "system" via Windows
i18n::{set_locale, locale, resolve_language, normalize_language_setting, system_languages,
       validate_catalog, placeholders, interpolate, LOCALES}
```

## `win` — surfaces (`src/win.rs`)

Every window is a `rune::SharedWindowSpec<Shell>` built by `win::Surface` and kept in a
registry by string key (`notch::KEY` = `"notch"`, `dock::KEY` = `"dock"`, `"dock-popup"`,
`start::KEY`, `run_dialog::KEY`, `settings_window::KEY`, `onboarding::KEY`, the overlay keys), so
any feature can place, show, focus, clip or close a window from a handler, a poll or another
thread. Generic Win32 lives in `platform::windows`/`monitor`; `win` only adds what Rune needs.

```rust
Surface::overlay(key, rect, view)  // borderless, transparent, topmost, no-activate tool window,
                                   // no taskbar entry; shown (notch, dock, HUDs, splash)
Surface::popup(key, rect, view)    // the same but it can take focus; hidden until
                                   // win::show/focus (Start, Run, onboarding, dock popup)
Surface::panel(key, rect, view)    // normal resizable window with a taskbar button; Mica
                                   // (Rune WindowBackdrop::Mica) where Windows supports it
  .role(Role)          // platform::windows::register once the HWND exists, unregister on close
  .title(..) .shown(bool) .min_size((w, h))   // logical; every surface defaults to (0, 0)
                                              // (Rune's default minimum is 420×400)
  .poll(fn) .on_key(fn) .on_focus(fn) .on_close(fn)
  .on_ready(fn)        // HWND registered and placed (UI thread)
  .on_dpi_change(fn)   // after Rune's ScaleFactorChanged/ScreenChanged: re-place here
  .titlebar(Titlebar)  // panels: own title bar, .window_drag() regions, Aero Snap kept
  .open() -> Option<WindowHandle>   // or .spec() for the raw SharedWindowSpec

// by key
is_open, handle, hwnd, rect, scale, place(key, IntRect), place_exact(key, IntRect),
show, hide, focus(key) -> bool, raise, close,
set_region(key, &[LogicalRect]), clear_region, set_panel_dark(key, dark)
LogicalRect::new(x, y, w, h, radius)                  // logical, window-relative
region_rects(&LogicalRect, scale) -> Vec<IntRect>     // rounded corners as conservative bands
to_px(&Monitor, f32), top_center/bottom_center/center(&Monitor, w, h) -> IntRect, scale_at(IntRect)
```

Geometry passed to `Surface` and `place` is in **physical** pixels; regions are **logical**.
Placement is re-applied once the HWND exists (Rune may restore a remembered position).
`place_exact` lands at exactly that rect when the move crosses into a monitor with another
DPI: the window is placed again when Windows gave it its suggested rect, and again after Rune's
resize for the new scale, until the next `place` (Start and Run use it). `focus` shows the
window and calls `SetForegroundWindow`; the result says whether Windows granted the
foreground (see `platform::start_menu::force_foreground` for the retry handshake), then focus
an element with `tx.focus(..)`.

A region clips painting *and* hit-testing (clicks outside it reach the window below): keep
shadows inside it. For an edge-attached tab, extend the region past the screen edge by the
radius so only the free corners are rounded (see `notch`). An empty slice makes the window
fully click-through and invisible.

## `anim` (`src/anim.rs`)

Element motion is Rune's (`El::motion`, transitions). `anim::motion` holds Kiri's tokens as
Rune values:

```rust
motion::EASE                       // cubic (0.22, 1, 0.36, 1)
motion::{FEEDBACK 150 ms, MENU 200 ms, ENTER 320 ms}   // rune::Curve tweens
motion::RISE                       // 8 px a menu or popup rises as it enters
motion::{SETTLE (ω 20, ζ 1), SETTLE_FAST (ω 30, ζ 1)}  // rune::Spring, critically damped
motion::dur::{FEEDBACK, MENU, ENTER}                    // as Durations, for timers
```

A small engine stays for values Kiri needs as numbers while they move (window regions and
hover bounds that follow an animated shape), driven from a `poll`:

```rust
SpringConfig { stiffness, damping, mass, rest_speed, rest_delta }  // ::SETTLE, SETTLE_FAST, …
SpringValue::new(v, cfg) .set_target(t) .snap(v) .step(dt) -> bool .value() .is_settled()
Tween::new(v, Duration, Easing) .set_target .snap .step .value      // retargets from current value
Easing::{Linear, CubicBezier(..), EASE, EASE_OUT, EASE_IN_OUT, KIRI}
SpringRect { x, y, w, h }  .set_target(x, y, w, h) .step(dt) .value() -> (x, y, w, h)
FrameClock::tick() -> dt, idle()
// let dt = clock.tick(); if value.step(dt) { tx.wake_after(Duration::from_millis(16)) }
```

Motion rules: one curve, the three durations, springs critically damped
(`SpringConfig::is_critically_damped`). Motion explains where something comes from; nothing
bounces, loops or wobbles for decoration.

## `ui` (`src/ui/`)

Controls are plain functions returning `El`, keyed with a key that must be unique within the
window (Rune keeps hover/press/focus state by key); callbacks get `&mut Shell, &mut Tx`.

```rust
kiri::{R_SCREEN 14, R_INSET 8, R_CONTROL 6, R_TAB 4}   // radius family from the mark
kiri::{HAIRLINE, FILL_REST, FILL_HOVER, FILL_SELECTED, POSITIVE, NEGATIVE, CAUTION}
kiri::{TEXT_CAPTION..TEXT_DISPLAY, W_REGULAR, W_MEDIUM, W_TITLE}
kiri::{CAPTION, BODY, BODY_MEDIUM, TITLE, HEADER, DISPLAY}   // TextStyles: text(..).font(kiri::BODY)
kiri::FONT ("Segoe UI Variable Text"), kiri::FONT_DISPLAY
kiri::{shadow(e, p, Elevation, away), hairline, floating(e, p, radius), on_accent,
       edge_tab(p, Edge, length), tab_corners(e, Edge, r), keycap}
glass::{tile, panel, edge_surface, well, track, control(e, p, GlassState), control_fg,
        raised, vgradient, danger, text_mix}
round_button, toggle, segmented, slider (on_change(s, value, done, tx)),
menu(p, key, Vec<MenuEntry>, min_width)  // MenuEntry::item(label, f).icon(..).danger()
tooltip(p, label)                       // hand-drawn tooltip; in-window tooltips use El::help
scroll_list(key)
select(..)                              // dropdown; the list is Windows' popup menu
stepper(..), color_picker(..)           // color picker's open flag is owned by the caller
input(..) / field(..)                   // Rune text_input + TextEdit kept in feature state
release_notes::view(blocks, p, unit), file_dialog::pick_file(filters)  // blocking: off the UI thread
icon(IconName::X | GlyphName::Y, size, color)   // tinted rune::Icon
mark(size, color), mark_image(MarkImage), decode_pixels(bytes)
```

Multi-colour SVGs (device art) are not icons: rasterize them into `rune::Pixels`
and draw with `El::pixels`. Kiri glyphs (`ui::glyphs`) are inline SVGs on lucide's 24 px grid.

Lucide icons: `native/scripts/gen-icons.mjs` reads its `ICONS` list from `lucide-react` and writes
`crates/kiri-app/assets/icons/*.svg` plus `src/ui/icon_names.rs` (`IconName`, `ICONS`). Re-run
with `bun native/scripts/gen-icons.mjs <path to node_modules/lucide-react>` after adding a name.

### Popups and menus

* Native context/select menus: `tx.popup_menu(PopupMenu::new().items(..), anchor_key, |s, id, tx| ..)`
  (`ui::select`).
* In-window popovers: `.anchored(key, Side, Align, gap)` + `.modal(click_outside, dismiss)`
  (`ui::color_picker`).
* Separate popup windows (Start, Run, the dock popup): `Surface::popup(..).open()` once, then
  `win::show/hide/focus(key)`; give the focus back with `start::restore_foreground(hwnd)`.

## `shell` (`src/shell/`)

`shell::open(s, tx, services)` opens the notch and the dock on the active monitor.
`surface_ready` (called from both surfaces' `on_ready`) starts `lifecycle::start_services()`
once both HWNDs are registered (production only: the hooks look the windows up by role).
`DisplayChanged` and `ActiveMonitorChanged` re-place both (`replace_all`).

## `dock` (`src/dock/`)

The dock replaces Windows' taskbar with Kiri's pill: a tab rising
from the bottom edge of the active monitor, centred, as wide as its content, square where it
meets the edge and rounded (`kiri::R_SCREEN`) on its free corners.

* **Window = the pill.** At rest the `Surface::overlay` window (`Role::Dock`) is exactly the pill:
  `kiri_logic::dock_layout::natural_width` wide, `(icon + 28) × kiri-scale` tall
  (`bar_height`, `dock::rect`), centred on the bottom edge. No window region and no
  hook-driven click-through: every pixel of the window is the dock's, every pixel beside or
  above it belongs to the window behind. When the content changes width, `dock::sync_rect`
  reports the new rect at once to `platform::shell::set_dock_bar_rect` (overlap loop, Start
  menu placement, tray menus), also while the dock is tucked, and `glide` moves the pill there.
  `kiri-dock-adaptive` stretches a fixed dock to the monitor less 24 px a side while the window
  in front is maximized (`Event::DockMaximized`).
* **Cells.** `kiri_logic::dock_layout` lays the pill out (pure, view points before
  `kiri-scale`; the views zoom by it): Start | Task View | [extras ·] pins [· running] [· extras]
  | hidden-tray chevron | Show desktop, 44 px tiles (`Metrics`: icon + 10) 12 px apart inside 10/9 px padding,
  1 px dividers (`DIVIDER_W` 5) before/after the extras and, with `kiri-dock-separator-enabled`,
  between pins and running apps. Gaps and dividers are split between the neighbours' hit
  areas and the padding belongs to the end slots, so every pixel of the pill hits a slot.
  Running apps that open or close wait (`dock_layout::Held`) while the pointer is on the pill
  or its popup, or a press, drag, popup or native tray menu is in progress: the pill is
  centred, so any change moves every cell, and it only re-lays out once the pointer is away. Pins and unpins apply at once. Apps
  that do not fit the monitor are cut from the end (running first).
* **Motion** (`glide.rs`). Only the drawing moves: `tucked`, the layout and `bar_rect` change at
  once, and hit-testing, tooltips and popups go by them. The pill slides out of the bottom edge
  (`SETTLE`) and back (`SETTLE_FAST`), and its width and tiles glide from its centre; new tiles
  fade in beside the one before them, removed ones just go. The window is never resized per frame: it is placed when a move
  starts, only if it doesn't already cover the pill's old and new place (`glide::stage`), and at
  the end exactly where it belongs. The drawing is relative to where the window was *placed*
  (`glide::origin`), so a late resize doesn't move it. Meanwhile presses beside or above the
  drawn pill do nothing, and don't count as pointing at the dock. `glide::step` runs in the
  dock's poll, which asks for frames only while something moves; an interrupted move goes on
  from its place and speed. Frames may stop (see `lifetime.rs`), so a `glide::Deadline` (800 ms)
  lands whatever still moves. Hiding the window or another monitor, size or DPI lands it at
  once. The first pins, windows and extras to load, a tucked dock and Windows' "Animation
  effects" off don't animate.
* **Look.** Tiles are a flat step above the dock (white 10 % / black 4 %, none with
  `kiri-dock-icon-only`, which draws icons 6 px larger); a hovered or menu-anchored slot gets
  the `FILL_REST` plate and its tile rises 2 px, a pressed one shrinks to 0.97 (springs on
  the tile's offset and scale); a dragged pin follows the pointer 4 px up at 1.1×. The running
  indicator is a 3 px tab on the bottom edge, 8/12/16 px for 1/2/3+ windows, quieter for
  background apps; it pulses while an app launches.
* **Actions on release.** `bar.rs` has one element that takes every press, move and right
  click and hit-tests them against the layout; the slots are drawn inert on top. A press
  records the slot, button, modifiers and the window in front (the dock never activates, so
  that is the user's app); the action runs on release, only on the slot that was pressed and
  only if the pointer did not travel past the drag slop (6 px, which starts dragging a pin
  instead). `actions.rs` runs it: Start (`start_menu::open_start`), Task View, extras, the
  chevron (toggles the hidden tray), and apps (tray-only apps open from their tray icon; one
  window toggles; several focus the most recent or show their previews when one was in front;
  Ctrl cycles; middle click or Shift starts a new instance; no window launches it). Win+1…9
  (`Event::DockWinNumber`) clicks the n-th pin. Blocking platform calls run through
  `app::spawn`; failures show a toast.
* **One popup window.** `popup.rs` owns one `Surface::popup` (`"dock-popup"`, created hidden
  in `on_ready`) for tooltips, window previews (live DWM thumbnails), toasts, the context menu
  with its "Kiri options" page, the hidden tray icons and Add App. The window is always exactly
  the card, its bottom touches the pill's top and it is centred on its slot, 8 px inside the
  monitor (`dock_layout::popup_origin`). Tooltips and previews don't take focus and close
  once the pointer is away from pill and popup; a toast closes after 5 s; menus, the tray and
  Add App take focus, close when it goes, and Escape hands it back. Menus, the tray, Add App and
  toasts fade in rising `motion::RISE`, clipped by the window; tooltips only fade; a popup that
  replaces another of its kind is there at once. `popup::close` ends the popup at once (state,
  focus) and only its picture fades, in a window that takes neither clicks nor focus; a new
  popup takes the window over and a deadline hides it without frames. `close_now` skips the
  fade (fullscreen, tuck, hide). Previews don't animate: DWM's thumbnails ignore Rune's opacity.
* **Auto-hide.** `kiri-dock-mode` = `fixed` (AppBar as tall as the pill across the monitor),
  `smart` (tucks while a window overlaps the pill, `Event::DockOverlap`) or `peek` (always
  tucked when idle). A tucked dock leaves its window as a 2 px strip as wide as the pill on the
  bottom edge (the rest of the edge stays the windows'); dwelling in the strip for
  `kiri-dock-edge-delay` brings the pill out; it tucks again 600 ms after the
  pointer left pill and popup. A fullscreen app (`VisibilityChange`) or `kiri-dock-enabled`
  off hides the window; the open Start menu keeps it up.
* **Taskbar hand-over.** In production `on_ready` calls `platform::shell::init_dock(mode)` off
  the UI thread: it shows the window, registers the AppBar in fixed mode (the platform never
  places the dock window; the app does) and hides Windows' taskbar (or disables the dock when
  `kiri-dock-enabled` is off). Setting changes call `toggle_dock`, `change_dock_mode` and, for
  icon size or scale in fixed mode, `sync_appbar`. Development instances never do; they
  start the window hooks themselves (read-only).
* **Data** (`data.rs`, `icons.rs`): pins (`pinned_apps.json` through `platform::apps`), running
  windows, tray apps and extras are loaded off the UI thread and re-synced every 10 s as a
  safety net. Icons are decoded at the physical size they are drawn at (Lanczos on
  premultiplied colour, never enlarged). `dock::read_only()`: a dev instance reads the shared
  data folder but never writes it.
* Cross-feature: `dock::dock_pinned(s, name, path)` and `dock::toggle_dock_pin(s, tx, name,
  path)` (Start menu "Pin to dock").

## `notch` (`src/notch/`)

The window (`Surface::overlay`, `Role::Notch`) spans
the active monitor's top edge (`appbar::NOTCH_WINDOW_HEIGHT` × `kiri-scale`, `notch::placement`);
`kiri-notch-mode` goes through `shell::change_notch_mode` (a dev instance only places the
window). Everything the notch knows lives in `NotchState`; `poll` runs its state machine
(decisions in the pure, tested `mode`, `rules`, `visibility`, `pulses` and `geometry`; carried out
by `navigation`, `hover`, `live`, `update_card`), steps the pill's springs by hand (`frame`), clips
the window to what is drawn
with `win::set_region` (pill, bubbles, tooltip, screen corners) and reports the pill and its
bubbles to
`shell::update_notch_rect` / `set_notch_visible`, hover to `set_notch_hovered`; `view` (in
`view.rs`) only draws, in CSS px under `Cx::zoom(kiri-scale)`. Every "pointer left" (Rune's
leave, the mouse hook's `NotchPointerLeft`, a pin ending) is checked against the real cursor
(`kiri_logic::notch_hover`) and held while it is still over the notch. When the open notch
switches to a smaller panel (a Command Center entry, the arrows), what the old panel covered
stays part of the notch for the hover (`switch_hold`) until the cursor goes back over the pill
or leaves that area: a panel shrinking under a still pointer is not the pointer leaving. The
window is tall enough for the largest panel (the Command Center with its media module); a test
checks every panel fits.

Presses: the notch's controls use `notch_press` (`NotchPress`), `on_press` plus a passive
`on_pressing_change`. While a press is held (`NotchState::pressing`) the open panel keeps its
size and the Command Center its layout (a player appearing does not push the controls under the
pointer), so the release lands on what was pressed; Rune runs the action only for a release on
the pressed element. Rows built from lists are keyed by their data (`notch::stable_key`), never
by position, so a list that reorders under a held press cannot hand it to another row.
`notch/tests.rs` (`whole`) drives the whole notch headlessly: it opens it as the user does and
clicks every Command Center control at its centre and near each edge.

Cross-feature API: `notch::alert(s, tx, DeviceAlert)` (device alerts, shortcut notes),
`replace`, `is_open`, `is_shown`, `mode`, `opening_panel`, `may_write_settings`. Shared
pieces: `notch::media::MediaState`, `notch::alerts`, `notch::roll::RollText` (rolling digits),
`notch::weather` (fetch/cache). A development instance (and a test) never writes settings or
caches (`notch::may_write_settings`). A panel shown on request as a sub-view is not remembered
as the last panel: the tab it was opened from is.

### Notch panels (`notch::panels`)

A panel is state (in `s.notch.panels`) plus functions the notch calls: `view`,
`preferred_size`, `on_open`/`on_close` (it became visible / hidden; switching panels is a close
and an open), `on_event`, `poll`. The notch draws a panel below its 36 px header row (clock,
arrows, status widgets), clipped to the pill.

- `PanelId` — `Music`, `Calendar`, `CommandCenter`, `System`, `Devices`, `Wifi`, `Bluetooth`,
  `Tray`, `Shelf`. Tabs (`TAB_PANELS`, wheel, arrows) are Calendar, Command Center, System and
  Devices, plus Music when media is present, filtered by their `kiri-*` switches; the rest are
  sub-views. A switched-off tab shown by a panel's `Show` request (the Command Center's entries
  to Devices and System) stays, as a sub-view, and is not remembered as the last panel.
- Requests: panels push a `NotchRequest` (`Open`, `Show`, `Close`, `SetPinned`, `Peek`,
  `ReleaseHover`, `Alert`) with `panels::request`; `notch::poll` drains them in order.
- `clock_override` replaces the header clock (the running timer); `bubbles` are small tabs beside the
  collapsed pill (`Bubble { key, side, width, content }`, shelf on the left, music on
  the right). They join the window region automatically.

Implemented panels:

- `quick` — Wi-Fi, Bluetooth, Connected devices, System and Background apps (`PanelId::Tray`).
  Lists load, scans and timers run only while a panel shows. Connected devices sizes the notch
  to its measured list (150–300 px). Device drawings are rasterized in colour by `quick::art`
  (Rune's SVG rasterizer, cached per drawing, palette and pixel size) in the end state of their
  connect animation. "Looks like" picks go to `kiri-device-looks` (in memory for a dev
  instance). Background apps shows one tile per running app with a notification-area icon
  (`platform::tray::get_tray_apps` while shown); a click activates the tray icon, a right click
  opens its native menu.
- `controls` (Command Center) is a grid of modules after iOS's Control Center
  (`controls/view.rs`): connectivity (Wi-Fi, Bluetooth, dock and notch mode) beside tall volume
  and brightness sliders, the media module while a player has a session, entries to Background
  apps, Devices, System and the shelf, and the round actions. Preview scenes `controls`,
  `controls-media`, `controls-basic` (no brightness or battery), `controls-basic-media`.
- `now_playing`, `controls`, `calendar` — `controls::levels` is the shared
  volume/brightness model (throttled writes, echo grace). Now Playing bakes its ambience glow per
  track on the CPU (`now_playing::ambience`). The timer (`calendar::timer`) sets the clock
  override while set, persists `kiri-timer-last-duration` and plays a synthesized WAV chime via
  `PlaySoundW` (`calendar::chime`).
- `shelf` — files and text dropped on the notch. `platform::shelf::register_drop_target`
  replaces Rune's own drop target on the notch window (Rune's `on_drop_files` takes files only);
  `ShelfDragEnter` opens the shelf and `ShelfDragLeave` restores the previous view; drag-out uses
  Rune's `drag_out`. Items persist in `shelf.json` (config dir; a dev instance uses
  `%TEMP%\kiri-shelf-<x>.json`) when `kiri-shelf-persist` is on.

## `overlay` (`src/overlay/`)

The volume HUD with its per-app mixer (left edge), the brightness HUD
(right edge), the startup splash and the auto-update splash. Every surface is a small
`Surface::overlay` sized to its content: the HUD windows are created once (hidden) and shown on
demand; the splashes are opened for their run and closed afterwards. None holds
`Role::Overlay` (`overlay::release_overlay_role`); the platform uses that role for setup focus
and click-through. Timers come back through `app::update`; a generation counter drops stale ones.

## `start` and `run_dialog`

Kiri's Start menu (backend `platform::start_menu`) and Run window (Win+R, backend
`platform::run_dialog`, logic `kiri_logic::run_dialog`) are focusable, topmost `Surface::popup`s
with no taskbar entry (`Role::Start`, `Role::Run`), created once and then only hidden between
opens, placed with `win::place_exact`. The Win key or Win+R is swallowed by Kiri's hook, so an
open takes the foreground with `start_menu::force_foreground` off the UI thread (retried once). With
an elevated app in front the hook hears nothing: `hooks::elevated` borrows the foreground for the
time that Win is held.
They close on Escape, a click outside, losing the focus and after launching something; Escape
and a click outside give the focus back (`start::restore_foreground`). Start's icons load lazily
(`start::icons::IconCache`, a small worker pool) and stay for the session. Start's open state is
reported with `start_menu::set_visible` so the dock stays up underneath.

A close is immediate for everything but the picture (`start::fade`, used by both). The state
changes and `on_hidden` is reported at once, the focus goes back in the next turn of the UI
thread, and the window becomes click-through and non-activating until the next show. The panel
leaves the view, Rune fades a frozen picture of it that takes no input (`motion::FEEDBACK`), then
timers draw a blank frame and hide the window 40 ms later; a generation counter drops them after a
reopen, which goes on from the picture. With "Animation effects" off there is no wait for a fade.
After a launch the window stays in front until it hides, so that Windows lets the new app come to
the front.

A shared window animates a commit only when input in that window caused it or its own `Tx` calls
`animated()`; the `Tx` of `app::update` and of bus events belongs to another window. The first
frame after a show lands whole too. That is why `Fade::poll`, run by the window itself, starts the
entrance one frame after the show and asks for the motion of each open and close.

In Start each page (pins, folder, all apps, search) has a key of its own and fades in as it rises
(`motion::MENU`); the last one goes at once. The search page keeps its key while the query changes,
so typing animates nothing but its first appearance.

## `settings_window` and `onboarding`

`settings_window`: a `Surface::panel` (`Role::Settings`) with Mica,
a custom title bar (`Titlebar`, no native caption controls), sidebar tabs and search. `open`
focuses an existing window instead of opening a second one; closing drops its page state.
Opened by `Event::OpenSettings` (tray, second launch, Start entry). Writes go through
`settings_window::set` → `Settings::set`; a dev instance only updates the running instance.
Background work (update checks, city search, dialogs) runs through `app::spawn`. The Start-icon
thumbnails are embedded from `crates/kiri-app/assets/start-icons/*.png`; the feature preview is
a static mock. Each tab's page has its own key, so it rises in when the tab changes and a setting
change leaves it in place; the sidebar's mark is one `matched` element that glides between rows.

`onboarding` (first-run setup): a `Surface::popup` column on the notch's monitor, registered as
`Role::Overlay` while open so `platform::onboarding::set_active` can make it interactive and
focused; the region clips it to the card. `Shell::onboarding.reveal` keeps the notch and dock
revealed while the tour introduces them.

## `shortcuts`

`shortcuts.json` in the config folder (format `kiri_logic::shortcuts`, Win32 pieces in
`platform::shortcuts`), its hotkeys and the runner (one thread per run). `shortcuts::toast`
shows a shortcut's note as a notch alert. `start_entries`/`start_id` feed the Start menu.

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
  `Installing` and `Event::RestartRequested`, so `app::shutdown(tx, true)` restores the taskbar,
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
  offers a fake update with sample notes 2.5 s after the notch starts (also shown in
  About), and `KIRI_UPDATE_DEMO=whats-new` for the "What's new" card. Nothing is fetched or
  written; *Install and restart* plays the download progress and then fails on purpose.

## Development switches

Everything below needs `KIRI_INSTANCE=<x>` (a shell-only instance) unless noted.

| switch | effect |
| --- | --- |
| `KIRI_INSTANCE=<x>` | Shell-only instance: own mutex, no services, tray, AppBars, taskbar changes or writes to the shared config folder. |
| named events `KiriQuit-<x>`, `KiriStart-<x>`, `KiriRun-<x>`, `KiriOnboarding-<x>` | Quit; toggle Start; open Run; open the onboarding tour (the installed Kiri owns the Win key and Win+R). |
| `KIRI_OPEN_SETTINGS=1` | Opens Settings at startup. |
| `KIRI_DOCK_DEV_MODE=fixed\|smart\|peek` | Overrides the dock mode in memory. |
| `KIRI_DOCK_DEV_LIFT=<px>` | Raises the dock by that many logical px, to inspect it beside an installed Kiri's dock. |
| `KIRI_NOTCH_MODE=fixed\|smart\|peek` | Overrides `kiri-notch-mode` in memory. |
| `KIRI_NOTCH_DEMO=music\|music-compact\|music-classic\|controls\|calendar\|timer` | Opens a panel with fake data. |
| `KIRI_DEV_PANEL=wifi\|bluetooth\|devices\|system\|tray` | Opens and pins that panel and starts the read-only device watchers. |
| `KIRI_DEV_MOCK=1` | Sample Wi-Fi/Bluetooth lists (actions still go to the real radios). |
| `KIRI_SHELF_DEMO=<path>\|<path>` or `text:<text>` | Replays a drop on the shelf. |
| `KIRI_AGENT_DEMO=1` | Replays a few agent sessions. |
| `KIRI_OVERLAY_DEMO=key\|volume\|mixer\|brightness\|update\|onboarding\|splash\|audio` | Replays overlay events (`audio` starts the real volume worker). |
| `KIRI_START_KEEP_OPEN=1` | Start stays open when it loses the focus. |
| `KIRI_UPDATE_DEMO=1\|available\|whats-new` | Fake update card (also in debug builds without `KIRI_INSTANCE`). |

Preview harnesses (debug builds, no `KIRI_INSTANCE` needed): instead of the shell, `main`
opens one plain window with fake data and no platform side effects. Rune's tooling renders a
scene headlessly, e.g. `KIRI_PANELS_PREVIEW=1 kiri.exe --snap music.png --scene music-classic
--settle`. Every scene has a `-light` variant.

* `KIRI_PANELS_PREVIEW=1` (`notch/panels/preview.rs`): the notch panels.
* `KIRI_OVERLAY_PREVIEW=1` (`overlay/preview.rs`): the HUDs, splashes and the Run window.
* `KIRI_SETTINGS_PREVIEW=1` (`settings_window/harness.rs`): one Settings tab or onboarding step,
  in the language of `KIRI_PREVIEW_LANGUAGE` (English without it).
* `KIRI_DOCK_PREVIEW=1` (`dock/preview.rs`): the dock's pill with fake apps (`dock`,
  `dock-hover`, `dock-icon-only`, `dock-extras`, `dock-large`, `dock-adaptive`; halfway
  through a move, `dock-rising`, `dock-growing`).

## Known Rune issues

* Debug builds need the 16 MiB main-thread stack (`build.rs`).
* The Start panel's closing transition scales to 0.98 (`start/view.rs`); besides the look, the
  scale makes Rune register its shader-backed layer passes, which the drag preview of a pinned
  tile needs (without it, a debug build panics while dragging: "shader-backed layer prepared
  without LAYER_SHADER_EFFECTS_HOOK registered").
