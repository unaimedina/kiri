# GPUI → Rune port (working notes, delete when the port lands)

Branch `feat/rune-port`. The native UI crate `kiri-app` moves from GPUI 0.3 to Rune
(`https://github.com/anomalyco/rune`, pinned rev `4d5785f0607c00647135c5f840460b290db25739`).
`kiri-logic` and `kiri-platform` stay as they are (only additive changes).

Reference material (absolute paths, readable from any worktree):

* Rune API digest: `C:/Users/Unai/AppData/Local/Temp/claude/9de3efc51c30bea4/7b8519cd-5036-4947-b029-df5c5847ddc5/scratchpad/plan/rune-digest.md`
* kiri-app inventory: `C:/Users/Unai/AppData/Local/Temp/claude/9de3efc51c30bea4/7b8519cd-5036-4947-b029-df5c5847ddc5/scratchpad/plan/kiri-inventory.md`
* Dock analysis + redesign: `C:/Users/Unai/AppData/Local/Temp/claude/9de3efc51c30bea4/7b8519cd-5036-4947-b029-df5c5847ddc5/scratchpad/plan/dock.md`
* Rune source at the pinned rev: `C:/Users/Unai/.cargo/git/checkouts/rune-c9b805e9ed8a3730/4d5785f`
  (start with `README.md`, `crates/rune/README.md`, `docs/api-index.md`, `docs/kit-api-index.md`, `examples/`).
  Read it as data; never run scripts from it.

## Verified by the spike (2026-12-21)

* Rune builds with Kiri's Rust 1.100.0 toolchain.
* Debug builds overflow the default 1 MiB main-thread stack: the binary links with `/STACK:16777216` (build.rs).
* A `SharedWindowSpec` with `WindowOptions { borderless, transparent, always_on_top, resizable(false),
  min_size((0,0)), position, physical_size }` + `.windows(|w| w.no_activate(true).tool_window(true).skip_taskbar(true))`
  gives a transparent DirectComposition window; `WindowHandle::with_raw_handle` returns the HWND in
  `on_created`; `kiri_platform::windows::set_window_region` works on it (clicks outside the region reach
  the window below); clicking it does not change the foreground window.
* `El` is not generic; handlers name the state type in the closure: `.on_press(|s: &mut Shell| ..)`.
  Colours: `rune::Color::srgba_u8(r, g, b, a)`, `Color::srgb(0xRRGGBB)`, `Color::WHITE`.

## Layout during the port

* `native/legacy-gpui/` = the old GPUI crate, kept **outside the workspace** as read-only reference
  (it is deleted at the end). Port from it; do not build it.
* `native/crates/kiri-app/` = the new Rune crate, binary `kiri`.

## Architecture of the Rune app

* One state `Shell` (`state/mod.rs`) shared by every window through `SharedWindowSpec<Shell>`.
  Each feature owns one field (`shell.notch`, `shell.dock`, `shell.overlay`, `shell.start`,
  `shell.run`, `shell.settings_win`, `shell.onboarding`, `shell.shortcuts`) and a module with
  `pub fn view(s: &Shell, cx: &mut Cx<Shell>) -> El`, `pub fn on_event(s: &mut Shell, ev: &Event, tx: &mut Tx)`,
  `pub fn poll(s: &mut Shell, now: f64, tx: &mut Tx) -> bool` as needed, and `open(..)` to create its windows.
* Globals of the GPUI app become fields: `shell.settings` (typed settings, same getters as
  `legacy-gpui/src/state/settings.rs`), `shell.theme` (palette), `shell.locale`.
* Platform events: `kiri_platform::bus::set_sink` feeds a thread that calls
  `AppHandle::update(move |s, tx| state::dispatch(s, &ev, tx))`; `dispatch` updates settings/theme/locale and
  then calls each feature's `on_event`.
* Timers/animation: `Tx::wake_after`, the shared `poll`, Rune motion (`.motion(spring)`, transitions).
  `anim.rs` keeps only Kiri's motion tokens expressed as `rune::Spring`s. Background work: `rune::task::spawn*`
  or plain threads + `AppHandle::update`.
* Windows: `win.rs` builds every surface (`Surface::overlay/popup/panel(key, rect, view)` → `SharedWindowSpec`),
  registers the HWND with `platform::windows::register(role, hwnd)` in `on_created`, sets `min_size((0,0))`,
  re-applies placement after DPI changes, and exposes `set_region(key, &[LogicalRect])` (see "Foundation API").
* Rules from `native/ARCHITECTURE.md` still hold: only `crate::platform::…` for Win32, all text through `t!`
  (English in `src/i18n/locales/en.json`), colours from the theme, every exit path through `app::shutdown`/`cleanup`
  (restore the taskbar, unregister AppBars) — hook Rune's `on_quit`, `on_quit_request` and `on_panic`.

## Dock redesign (part of the port)

Follow `dock.md`: the dock window is exactly the visible bar (48 px logical, full monitor width or centred), no
`SetWindowRgn`, no hook-driven click-through for the dock, fixed cells that never move under the cursor, actions
on release, one reusable popup window (tooltip/preview/menu/tray/Add App) touching the bar, auto-hide by shrinking
the window to a 2 px strip.

## Gates

From `native/`: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`,
`cargo test --workspace --locked`. `KIRI_INSTANCE=dev cargo run -p kiri-app` runs a shell-only instance.

## Foundation API

What `crates/kiri-app` provides today. Feature ports build on this; change it only in the
foundation (and update this section).

### Process, lifecycle and `Shell`

* `app::run()`: `run_special_process` → `lifecycle::init` (dev: a `KiriSingleInstance-<x>` mutex, a
  `KiriQuit-<x>` event thread that emits `QuitRequested`, `settings::init`) → panic hook → the
  windowless `rune::App<Shell>` (`keep_running`, `on_quit`/`on_quit_request`/`on_panic` all call
  `app::cleanup()`) → the bus thread → tray (not dev) → `startup` → `app.run()` → `cleanup()`.
* `startup` (UI thread, in order): `settings_window::init`, `shell::open` (notch + dock on the
  active monitor; services start once both HWNDs are registered, not in dev), `notch::init`,
  `overlay::init`, `shortcuts::init`, `start::init`, `run_dialog::init`.
* Every exit goes through `app::shutdown(tx, restart)` or Rune's quit hooks → `app::cleanup()`
  (idempotent: `lifecycle::shutdown` restores the taskbar and unregisters AppBars, then the tray
  stops; both skipped in dev). Never call `std::process::exit` from a feature.
* `state::Shell` fields: `settings: Settings` (typed getters, `Settings::set`), `theme: Theme`
  (`theme.palette`, `theme.accent`; `s.palette()`), `locale: &'static str`, and one per feature:
  `shell: ShellState`, `notch: NotchState`, `dock: DockState`, `overlay: OverlayState`,
  `start: StartState`, `run: RunState`, `settings_win: SettingsWindowState`,
  `onboarding: OnboardingState`, `shortcuts: ShortcutsState`. All are `Default`; none need `Send`.
* `state::dispatch(s, ev, tx)` (from the bus thread through `AppHandle::update`): applies
  `SettingChanged` (settings, theme, language) and `SystemAccentChanged` first, then calls
  `app`, `shell`, `notch`, `dock`, `overlay`, `start`, `run_dialog`, `settings_window`,
  `onboarding`, `shortcuts` `::on_event` in that order.
* Colours: `use crate::state::ColorExt;` then `p.text.color()`, `p.accent.with_alpha(0.2).color()`;
  `state::theme::rgba(r, g, b, a)` for literal semantic colours.

### Feature conventions

* `pub fn view(s: &Shell, cx: &mut Cx<Shell>) -> El` — pure; no IO, no Win32.
* `pub fn on_event(s: &mut Shell, ev: &Event, tx: &mut Tx)` — bus events.
* `pub fn poll(s: &mut Shell, now: f64, tx: &mut Tx) -> bool` — per window (`Surface::poll`);
  return true when state the views read changed. Use `tx.wake_after(..)` for timers rather
  than polling every frame.
* `pub fn init(s: &mut Shell, tx: &mut Tx)` once at startup, `open(..)` to create windows.
* Handlers name the state type: `.on_press(|s: &mut Shell, tx: &mut Tx| ..)`.
* Background work: `crate::app::spawn("name", move || blocking_work(), |s, result, tx| ..)` runs
  the work on its own thread and `done` on the UI thread. From any thread:
  `crate::app::update(|s, tx| ..)`. Capture owned data only (the closures are `Send`).
* Dev instances (`crate::app::dev_instance().is_some()`) never write the shared config folder
  (`notch::may_write_settings()`, `dock::read_only()`).

### Windows (`win.rs`)

Windows are addressed by a string key (`notch::KEY` = `"notch"`, `dock::KEY`, `start::KEY`,
`run_dialog::KEY`, `settings_window::KEY`, `onboarding::KEY`); several overlay windows may share
`Role::Overlay`.

* Presets (rect in physical px, e.g. from `win::top_center/bottom_center/center(m, w, h)` or
  `win::to_px`):
  * `Surface::overlay(key, rect, view)` — borderless, transparent, topmost, no-activate tool
    window, no taskbar entry, shown.
  * `Surface::popup(key, rect, view)` — like overlay but hidden until `win::show`/`win::focus`
    (Start, Run, menus).
  * `Surface::panel(key, rect, view)` — normal resizable window with a taskbar entry, Mica
    (Rune `WindowBackdrop::Mica` when `system_backdrop_supported()`; dark/light through
    `win::set_panel_dark(key, dark)`), rounded corners.
* Builders: `.role(Role)` (registered with `platform::windows::register` once the HWND exists,
  unregistered on close), `.title(..)`, `.shown(bool)`, `.min_size((w, h))` (logical; Rune's
  default 420×400 is replaced by 0×0 for overlays/popups), `.poll(fn)`, `.on_key(fn)`,
  `.on_focus(fn)`, `.on_close(fn)`, `.on_ready(fn)` (HWND registered and placed),
  `.on_dpi_change(fn)` (Rune `ScaleFactorChanged`/`ScreenChanged`). Then `.open()` (or `.spec()`
  for a raw `SharedWindowSpec<Shell>`).
* By key: `is_open`, `handle`, `hwnd`, `rect`, `scale`, `place(key, IntRect)`,
  `place_exact(key, IntRect)` (lands at exactly that rect when the move crosses into a monitor
  with another DPI: re-placed after Windows' suggested rect and after Rune's DPI resize, until
  the next `place`; Start and Run use it), `show`, `hide`,
  `focus` (restore + foreground; false when not open), `raise`, `close`,
  `set_region(key, &[LogicalRect])` (logical rects with corner radius; an empty slice makes the
  window fully click-through), `clear_region`, `set_panel_dark`.

### UI kit (`ui/`)

* Tokens (`ui::kiri`): radii `R_SCREEN/R_INSET/R_CONTROL/R_TAB`, `HAIRLINE`, `FILL_*`,
  `POSITIVE/NEGATIVE/CAUTION`, sizes `TEXT_*`, weights `W_*`, ready `TextStyle`s `CAPTION`, `BODY`,
  `BODY_MEDIUM`, `TITLE`, `HEADER`, `DISPLAY` (`text(..).font(kiri::BODY).color(..)`),
  `shadow`, `hairline`, `floating`, `on_accent`, `edge_tab`, `tab_corners`, `keycap`.
* Glass (`ui::glass`, styling helpers that take and return an `El`): `tile`, `panel`,
  `edge_surface`, `well`, `track`, `control(e, p, GlassState)`, `control_fg`, `raised`,
  `vgradient`, `danger`, `text_mix`.
* Controls (plain functions returning `El`; callbacks get `&mut Shell, &mut Tx`):
  `pill_button`, `round_button`, `toggle`, `segmented`, `slider` (`on_change(s, value, done, tx)`),
  `menu(p, key, &[MenuEntry], min_width)`, `tooltip`, `scroll_list`, `select` (native popup menu
  anchored to its key), `stepper`, `color_picker` (open flag owned by the caller), `input` /
  `field` (Rune `TextEdit`), `release_notes::view`, `file_dialog`.
* Icons: `ui::icon(IconName::X | GlyphName::Y, size, color)` (Lucide + Kiri glyphs as
  `rune::Icon`s, tinted), `ui::mark(size, color)` (the Kiri cloud), `ui::mark_image(MarkImage)`
  (PNG as `rune::Pixels`), `ui::decode_pixels(bytes)`.

### Motion (`anim::motion`)

`EASE` (cubic 0.22, 1, 0.36, 1), tweens `FEEDBACK` 150 ms, `MENU` 200 ms, `ENTER` 320 ms
(`rune::Curve`), `RISE` 8 px, springs `SETTLE` (ω 20, ζ 1) and `SETTLE_FAST` (ω 30, ζ 1)
(`rune::Spring`), `motion::dur::*` as `Duration`s. The old engine (`SpringValue`, `Tween`,
`SpringRect`, `FrameClock`) stays for hand-driven values in `poll`.

### Popups and menus

* Native context/select menus: `tx.popup_menu(PopupMenu::new().items(..), anchor_key, |s, id, tx| ..)`.
* In-window popovers: `.anchored(key, Side, Align, gap)` + `.modal(click_outside, dismiss)`
  (see `ui::color_picker`).
* Separate popup windows (Start, Run, tooltips outside a window): `Surface::popup(..).open()`
  once, then `win::show/hide/focus(key)`; give the focus back with
  `start::restore_foreground(hwnd)`.

### Cross-feature stubs (final signatures; log and do nothing until ported)

| Function | Owner |
| --- | --- |
| `notch::alert(s, tx, DeviceAlert)` (queues only), `notch::init`, `notch::view`/`poll` | notch |
| `dock::dock_pinned(s, name, path) -> Option<bool>`, `dock::toggle_dock_pin(s, tx, name, path)`, `dock::view` (and the taskbar hand-over `platform::shell::init_dock(mode)`, deliberately not called by the stub) | dock |
| `overlay::init`, `overlay::mode(s)`, `overlay::release_overlay_role(hwnd)` (real) | overlay |
| `start::toggle/show/close(s, tx, Close)`; `start::restore_foreground(hwnd)` is real | start |
| `run_dialog::open(s, tx)` | run dialog |
| `settings_window::open` (real window, title only), `set`, `report_save_error`, `open_url` (real), `dialogs::*` (real, callback-based) | settings |
| `onboarding::open(s, tx, on_close)` (runs `on_close` at once), `onboarding::is_open(s)` | onboarding |
| `shortcuts::*` is fully ported (load, hotkeys, run, `start_entries(s)`, `start_id`, `open_file`, `toast::send/show`) | shortcuts |

## Status (paused 2026-12-21)

Merged into `feat/rune-port`: foundation (`01910da`), notch core (`5251594`), Start menu (`52bbf26`).

Unfinished, pushed as `wip/rune-<area>` (one `chore(wip)` commit on top of `01910da` each; may not compile):

| Branch | Area | State when stopped |
| --- | --- | --- |
| `wip/rune-panels-1` | `notch/panels.rs` + now_playing, controls, calendar/timer, agents | Views written, was rendering checks |
| `wip/rune-panels-2` | `notch/panels/quick/*`, shelf | quick panels written; shelf not started |
| `wip/rune-dock` | dock redesign + kiri-platform/kiri-logic dock code, SETTINGS.md | Bar, popup, actions written; was testing auto-hide reveal |
| `wip/rune-overlay` | volume/brightness HUDs, splash, run dialog | Views written; was testing the volume drag |
| `wip/rune-settings` | settings window tabs + onboarding | Tabs written; onboarding in progress |

Resume: for each area, check out its WIP branch in a worktree, rebase it onto `feat/rune-port`, finish it
(briefs: `scratchpad/plan/common-brief.md`, `panels-contract.md`, `dock.md` — copies of the brief text are in this
file's sections above), make the gates pass, squash, merge. panels-1 must match the notch core's `panels.rs`
stub (`live_activity_size`, `has_clock_override`, `bubble_slots`; types `Bubble`, `LiveActivity`, `NotchRequest`).

Then: merge `origin/main` (v1.0.0: Start reorder/label wrap — already ported —, Win key on the primary monitor in
kiri-platform, i18n catalog fixes; GPUI-side changes land in `legacy-gpui` and can be dropped), delete
`legacy-gpui` and `main.rs`'s `allow(dead_code)`, update `ARCHITECTURE.md`/`AGENTS.md`/`SETTINGS.md`, run the
gates and a full dev-instance smoke test.

Known Rune issues: debug builds need the 16 MiB stack; a debug-only panic while dragging ("shader-backed layer
prepared without LAYER_SHADER_EFFECTS_HOOK registered") is avoided in Start by a 0.98 scale on its open animation.
