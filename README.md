<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/readme/hero-dark.png">
  <img src="docs/readme/hero-light.png" width="100%" alt="Kiri: a small mist cloud above the word Kiri and the tagline">
</picture>

<br>

A desktop shell for Windows that replaces the taskbar with a dock, a notch and a Start menu.

[Features](#features) · [Requirements](#requirements) · [Install](#install) · [Build from source](#build-from-source) · [Settings file](#settings-file) · [Translating](#translating) · [License](#license)

</div>

<br>

Kiri (霧, "mist") runs alongside Explorer and takes over the bottom and top edges of the screen. While it runs, the Windows taskbar is hidden: the dock holds your apps, the notch at the top holds media, status and quick controls, and the Win key opens Kiri's own Start menu. Quitting Kiri brings the taskbar back.

Kiri is a native Rust app built on the [Rune](https://github.com/anomalyco/rune) UI framework, in [`native/`](native/). The original Tauri and React app is still in the repository, but releases are built from the native one.

## Features

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/readme/banner-dock-dark.png">
  <img src="docs/readme/banner-dock-light.png" width="100%" alt="Dock">
</picture>

<p align="center"><img src="docs/readme/dock.png" width="840" alt="The dock at the bottom edge of the screen with the Start button, pinned apps, a divider and running apps, each with a mark under it while it has open windows"></p>

- Pinned and running apps, with drag to reorder, window thumbnails on hover and context menus.
- Three modes: fixed (reserves screen space like the taskbar), smart (the default; tucks away while a window overlaps it) and peek (stays tucked until the cursor rests on the bottom edge).
- Optional full-width layout while a window is maximized, in fixed mode.
- Win+1 to Win+9 open or switch to the matching pinned app.
- An Add App popup to search running and installed apps and pin them.
- Optional extras: drives, known folders, your own folders and the Recycle Bin.
- Optional hidden-icons button for notification-area apps, and an optional Task View button.

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/readme/banner-notch-dark.png">
  <img src="docs/readme/banner-notch-light.png" width="100%" alt="Notch">
</picture>

<p align="center"><img src="docs/readme/notch.png" width="896" alt="Two expanded notches: the Music panel with a choice of apps, album art, playback controls and a volume slider, and Command Center with Wi-Fi, Bluetooth, dock mode and notch mode buttons, tall volume and brightness sliders, playback controls, entries to other panels and quick buttons"></p>

<p align="center"><sub>The Music panel and Command Center</sub></p>

A pill at the top of the screen that shows the clock and status, and expands into panels on hover. Scroll or use the arrows to switch panels.

- **Music:** album art, track info, playback controls and a visualizer. When several apps have media, pick which one it shows and controls.
- **Command Center:** Wi-Fi, Bluetooth, dock and notch modes, volume and brightness sliders, playback controls while something plays, and quick buttons such as Do Not Disturb and energy saver. It also opens the background apps from the notification area, connected devices, system usage and the file shelf.
- **Calendar:** a month view with a timer.
- **System:** processor, memory, storage, network and graphics usage.
- **Connected devices:** Bluetooth and wired devices with their battery levels.
- **Status widgets:** battery and weather in the collapsed pill.
- **File shelf:** drop files or text on the notch to hold them, then drag them out where you need them.
- **Coding agents:** live activity for Claude Code, Codex and OpenCode sessions, once connected in Settings → Integrations.

Like the dock, the notch can be fixed, smart or peek.

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/readme/banner-start-dark.png">
  <img src="docs/readme/banner-start-light.png" width="100%" alt="Start menu">
</picture>

<p align="center"><img src="docs/readme/start-menu.png" width="720" alt="The Start menu above the dock, showing the search field, the power button, the Pinned and All apps tabs and a grid of pinned apps with a Tools folder"></p>

- Opens from the dock's Start button or a single press of the Win key.
- Search, a Pinned tab you arrange yourself by dragging apps into order or into folders, and power options.
- All apps can be shown as a list or a grid, filtered to desktop or Store apps, and jumped through by letter.
- Right-click an app to pin it, run it as administrator, open its file location or uninstall it.
- Win+R opens Kiri's own Run box, which shares its history with the Windows one. You can switch back to the Windows box in Settings.

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/readme/banner-overlays-dark.png">
  <img src="docs/readme/banner-overlays-light.png" width="100%" alt="Overlays">
</picture>

<p align="center"><img src="docs/readme/overlays.png" width="480" alt="The volume HUD with its per-app mixer on the left edge of the screen and the brightness HUD on the right edge"></p>

- A volume HUD on the left edge of the screen with a per-app mixer.
- A brightness HUD on the right edge.

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/readme/banner-settings-dark.png">
  <img src="docs/readme/banner-settings-light.png" width="100%" alt="Settings">
</picture>

<p align="center"><img src="docs/readme/settings.png" width="840" alt="The Settings window on the General page, with a clock preview, a searchable sidebar grouped into App, Desktop and More, and the language, launch at login, update indicator and 24-hour time settings"></p>

- A Settings window with General, Appearance, Notch, Dock, Start menu, Overlays, Integrations, Shortcuts and About tabs.
- A first-run tour that introduces the dock and notch.
- Everything is stored in a plain JSON file. Edits to that file apply while Kiri is running.

### Shortcuts

A shortcut is a named list of steps, such as opening an app, running a command, changing the volume or asking a coding agent. Start one from a hotkey, the Start menu or Settings → Shortcuts. They live in a JSON file that you edit in any text editor; [`docs/SHORTCUTS.md`](docs/SHORTCUTS.md) describes the format.

## Requirements

- Windows 10 or Windows 11 (64-bit). Kiri is developed and checked on Windows 11. On Windows 10 and Windows 11 21H2 the Settings window has a solid background instead of Mica, which needs Windows 11 22H2 or later.

## Install

Download `kiri-<version>-x64.msi` from the [Releases page](https://github.com/unaimedina/kiri/releases) and run it. It installs Kiri for your user only, into `%LOCALAPPDATA%\Programs\Kiri`, without asking for administrator rights, adds Kiri to the Start menu and to Settings → Apps, and can start Kiri when it finishes. Releases are published automatically from `main`, each with a `.sha256` checksum per download.

Kiri updates itself from the same releases (Settings → About → Check for updates, or on startup when "Automatic updates" is on). When it finds a new version on startup, the notch shows the release notes with the option to install it or leave it for later. An installed Kiri updates by running the new MSI: Kiri quits, restores the taskbar, Windows Installer replaces it and Kiri starts again.

To uninstall, use Settings → Apps → Installed apps → Kiri. A running Kiri is closed first and the taskbar comes back. "Start with Windows" is turned off, but your settings in `%APPDATA%\com.unaimedina.kiri` are kept, so a later install picks them up; delete that folder (and `%LOCALAPPDATA%\com.unaimedina.kiri`, the diagnostics log) to remove everything.

> [!NOTE]
> The installer and the exe are not code-signed yet, so Windows SmartScreen may say it "protected your PC" when you open the MSI. Choose **More info** → **Run anyway**, after checking the download against its `.sha256` if you like (`Get-FileHash kiri-<version>-x64.msi`).

Prefer no installer? Each release also has `kiri-<version>-windows-x64.zip` with a portable `kiri.exe`: put it anywhere you can write to and run it. A portable copy updates by replacing its own exe. You can also build Kiri from source.

## Build from source

You need [rustup](https://rustup.rs/) and the Visual Studio C++ build tools. The Rust versions are pinned, so rustup installs the right one on first build:

| Path | Rust |
| --- | --- |
| `native/rust-toolchain.toml` | 1.100.0 (the native app) |
| `rust-toolchain.toml` | 1.95.0 (the legacy Tauri app in `src-tauri/`) |

On Windows on ARM, also install the Visual Studio C++ ARM64 build tools and the Clang component, and put Clang on `PATH` (the `ring` crate needs it).

Run the native app:

```powershell
git clone https://github.com/unaimedina/kiri.git
cd kiri/native
cargo run -p kiri-app
```

> [!IMPORTANT]
> Kiri hides the Windows taskbar while it runs and restores it when you quit. Quit from the tray icon (**Quit Kiri**), not by killing the process. If Kiri crashes, a watchdog process restores the taskbar, and the next launch checks for it again.

To work on the UI beside an installed copy, start a shell-only development instance. It opens its own windows but does not hide the taskbar, register AppBars, add a tray icon or start the background services:

```powershell
$env:KIRI_INSTANCE = "dev"; cargo run -p kiri-app
```

[`native/ARCHITECTURE.md`](native/ARCHITECTURE.md) describes the crates and the development switches. Before sending a change, run the same checks as CI from `native/`:

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

See [`CONTRIBUTING.md`](CONTRIBUTING.md) for how to contribute.

The legacy Tauri app also needs [Bun](https://bun.sh/) 1.4: run `bun install`, then `bun run tauri dev` from the repository root. See [`AGENTS.md`](AGENTS.md) for its commands and checks.

## Settings file

Settings live in `%APPDATA%\com.unaimedina.kiri\settings.json`, a flat object of `kiri-` keys with string values. Kiri watches the file and applies changes made in a text editor. [`SETTINGS.md`](SETTINGS.md) lists every key.

## Translating

Kiri is available in English, Spanish, French, Italian, Russian, and Brazilian and European Portuguese. Any message without a translation falls back to English, so partial translations are welcome. [`TRANSLATING.md`](TRANSLATING.md) explains how to contribute without setting up a development environment.

## Project layout

| Path | Contents |
| --- | --- |
| `native/crates/kiri-app` | The Rune app: dock, notch, Start menu, Run box, overlays, Settings, onboarding |
| `native/crates/kiri-platform` | Windows services: hooks, media, audio, AppBars, taskbar, settings file |
| `native/crates/kiri-logic` | Pure logic shared by the app, with no Win32 or UI framework |
| `src/` | The legacy React and TypeScript frontend, and the translation catalogs both apps use |
| `src-tauri/` | The legacy Tauri backend |
| `installer/` | The MSI installer (WiX) and its build and test scripts |
| `integrations/` | The hooks and plugins that connect coding agents to the notch |
| `public/` | Logo and app images |
| `docs/readme/` | The illustrations in this file, with their SVG sources |

## License

Kiri is licensed under the [GPL-3.0](LICENSE).
