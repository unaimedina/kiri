<div align="center">

<img src="public/kiri-aura.png" width="96" alt="Kiri logo: a small mist cloud with two eyes" />

# Kiri

A desktop shell for Windows that replaces the taskbar with a dock, a notch and a Start menu.

</div>

Kiri (霧, "mist") runs alongside Explorer and takes over the bottom and top edges of the screen. While it runs, the Windows taskbar is hidden: the dock holds your apps, the notch at the top holds media, status and quick controls, and the Win key opens Kiri's own Start menu. Quitting Kiri brings the taskbar back.

Kiri is a fork of [Bloom](https://github.com/little-systems/bloom) by sehaz. It is being rebuilt as a native Rust app on GPUI, Zed's UI framework, in [`native/`](native/); the original Tauri and React app is still in the repository while the port is finished.

## Features

### Dock

- Pinned and running apps, with drag to reorder, window thumbnails on hover and context menus.
- Three modes: fixed (reserves screen space like the taskbar), smart (hides when a full-screen window covers it) and peek (appears when the cursor rests on the bottom edge).
- Optional full-width layout while a window is maximized, in fixed mode.
- Win+1 to Win+9 open or switch to the matching pinned app.
- An Add App popup to search running and installed apps and pin them.
- Optional extras: drives, known folders, your own folders and the Recycle Bin.
- Optional hidden-icons button for notification-area apps, and an optional Task View button.

### Notch

A pill at the top of the screen that shows the clock and status, and expands into panels on hover. Scroll or use the arrows to switch panels.

- **Music:** album art, track info, playback controls and a visualizer.
- **Command Center:** Wi-Fi, Bluetooth, Do Not Disturb, volume and brightness, and a list of background apps from the notification area.
- **Calendar:** a month view with a timer.
- **System:** processor, memory, storage, network and graphics usage.
- **Connected devices:** Bluetooth and wired devices with their battery levels.
- **Status widgets:** battery and weather in the collapsed pill.
- **File shelf:** drop files or text on the notch to hold them, then drag them out where you need them.
- **Coding agents:** live activity for Claude Code, Codex and OpenCode sessions, once connected in Settings → Integrations.

Like the dock, the notch can be fixed, smart or peek.

### Start menu

- Opens from the dock's Start button or a single press of the Win key.
- Search, a Pinned tab you arrange yourself, and power options.
- All apps can be filtered to desktop or Store apps and has an A–Z index to jump between letters.

### Overlays

- A volume HUD on the left edge of the screen with a per-app mixer.
- A brightness HUD on the right edge.

### Settings

- A Settings window with General, Appearance, Notch, Dock, Overlays, Integrations and About tabs.
- A first-run tour that introduces the dock and notch.
- Everything is stored in a plain JSON file. Edits to that file apply while Kiri is running.

## Requirements

- Windows 11. Kiri is developed and checked on Windows 11. Some parts depend on it: notification-area discovery is not implemented for Windows 10, and the Mica backdrop needs Windows 11.

## Install

Kiri has no release yet. Build it from source.

## Build from source

You need [rustup](https://rustup.rs/) and the Visual Studio C++ build tools. The Rust versions are pinned, so rustup installs the right one on first build:

| Path | Rust |
| --- | --- |
| `native/rust-toolchain.toml` | 1.100.0 (the native app; GPUI requires it) |
| `rust-toolchain.toml` | 1.95.0 (the legacy Tauri app in `src-tauri/`) |

On Windows on ARM, also install the Visual Studio C++ ARM64 build tools and the Clang component, and put Clang on `PATH` (the `ring` crate needs it).

Run the native app:

```powershell
git clone <this repository>
cd kiri/native
cargo run -p bloom-app
```

> [!IMPORTANT]
> Kiri hides the Windows taskbar while it runs and restores it when you quit. Quit from the tray icon (**Quit Kiri**), not by killing the process. If Kiri crashes, a watchdog process restores the taskbar, and the next launch checks for it again.

To work on the UI beside an installed copy, start a shell-only development instance. It opens its own windows but does not hide the taskbar, register AppBars, add a tray icon or start the background services:

```powershell
$env:BLOOM_INSTANCE = "dev"; cargo run -p bloom-app
```

[`native/ARCHITECTURE.md`](native/ARCHITECTURE.md) describes the crates, the development switches and the checks to run before a change (`cargo clippy -p bloom-app --all-targets -- -D warnings`, `cargo test -p bloom-app`).

The legacy Tauri app also needs [Bun](https://bun.sh/) 1.4: run `bun install`, then `bun run tauri dev` from the repository root. See [`AGENTS.md`](AGENTS.md) for its commands and checks.

## Settings

Settings live in `%APPDATA%\com.unaimedina.bloom\settings.json`, a flat object of `bloom-` keys with string values. Kiri watches the file and applies changes made in a text editor. [`SETTINGS.md`](SETTINGS.md) lists every key.

## Translating

Kiri is available in English, Spanish, French, Italian, Russian, and Brazilian and European Portuguese. Any message without a translation falls back to English, so partial translations are welcome. [`TRANSLATING.md`](TRANSLATING.md) explains how to contribute without setting up a development environment.

## Project layout

| Path | Contents |
| --- | --- |
| `native/crates/bloom-app` | The GPUI app: dock, notch, Start menu, overlays, Settings, onboarding |
| `native/crates/bloom-platform` | Windows services: hooks, media, audio, AppBars, taskbar, settings file |
| `native/crates/bloom-logic` | Pure logic shared by the app, with no Win32 or GPUI |
| `src/` | The legacy React and TypeScript frontend, and the translation catalogs both apps use |
| `src-tauri/` | The legacy Tauri backend |
| `public/` | Logo and app images |

The crates, binary and settings keys still use the `bloom` name from the original project.

## Credits

Kiri is forked from [Bloom](https://github.com/little-systems/bloom), created by [sehaz](https://github.com/SehajveerSingh2005) with its contributors. Most of what Kiri does was designed and built there first; the native app is a port of that work.

## License

[GPL-3.0](LICENSE).
