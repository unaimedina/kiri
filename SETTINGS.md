# Kiri Settings Reference

## Agent notifications

`kiri-agent-alerts-enabled` is a string boolean, default `"true"`, controlling
Claude Code, Codex and OpenCode live activities and notch notifications. Each agent must also be
connected in Settings → Integrations. Hooks/plugins live in the agent's own user
configuration; bridge details live under `agents/` in Kiri's app config directory.
See [agent integration details](integrations/README.md).

All settings are stored in `settings.json` in the app config directory (`%APPDATA%/com.unaimedina.kiri/`). The file is a flat JSON object with `kiri-` prefixed keys. Kiri watches this file for external changes and applies them in real-time. A settings folder from before the rename is copied and its keys renamed on first start; imported files with old keys are migrated the same way.

## Quick Start

Edit `settings.json` with any text editor while Kiri is running. Changes are applied immediately — no restart required.

```json
{
	"kiri-dock-enabled": "true",
	"kiri-dock-mode": "smart",
	"kiri-theme-mode": "dark",
	"kiri-scale": "1.0"
}
```

## Language

`kiri-language` is a string: `"system"` (default), `"en"`, `"ru"`, `"fr"`, `"es"`, `"pt-BR"`, or `"pt-PT"`. Set it in Settings → General → Language. Changes apply live across the webviews and native tray. Removing the key restores System default. Unsupported languages use English. Exact regional matches are preferred; Brazilian and European Portuguese are distinct. Missing or invalid translated messages use English individually, and no network connection is needed. Starter language catalogs may be empty until contributors translate them.

## Settings Keys

### Dock

`kiri-dock-show-hidden-icons` (`"true"` / `"false"`, default `"false"`) adds an upward-arrow button at the right end of the dock. Its attached popup shows tray icons not already represented in the dock. Left-click activates an icon; right-click opens its native tray menu. It reuses the existing tray refresh and tray discovery (Windows 11 and the classic Windows 10 notification area), including its exclusion of Explorer-hosted system icons. When enabled, unpinned apps that only run in the background move to this popup instead of staying in the dock; pin an app to keep it in the dock.

| Key                                | Type                             | Default       | Description                                                                                                                                                                      |
| ---------------------------------- | -------------------------------- | ------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `kiri-dock-show-hidden-icons`     | `"true"` / `"false"`             | `"false"`     | Add the hidden-tray button. Unpinned background apps move into its popup.                                                                                                        |
| `kiri-dock-hidden-background-paths` | JSON array                     | `"[]"`        | Lowercase app paths kept out of the dock while they have no open window. Set from an unpinned app's context menu; clear with Kiri Options → Show Hidden Background Apps.        |
| `kiri-dock-enabled`               | `"true"` / `"false"`             | `"true"`      | Show or hide the Kiri Dock (taskbar replacement).                                                                                                                               |
| `kiri-dock-mode`                  | `"fixed"` / `"smart"` / `"peek"` | `"smart"`     | Dock visibility behavior. **fixed** = always visible; an AppBar as tall as the dock reserves the bottom of the screen. **smart** = tucks into a 2px strip (as wide as the dock) on the bottom edge while a window overlaps the dock. **peek** = tucked until the cursor rests on the bottom edge under it. A tucked dock comes back when the cursor rests in its strip and tucks again 600ms after the cursor left the dock and its popups. |
| `kiri-dock-edge-delay`            | milliseconds `"0"`–`"2000"`      | `"200"`       | In smart/peek mode, how long the cursor must rest against the bottom screen edge before the dock appears. `"0"` reveals instantly.                                               |
| `kiri-dock-preview-enabled`       | `"true"` / `"false"`             | `"true"`      | Show live window previews when hovering a running app in the dock (and when clicking an app with several windows while one of them is in front).                                 |
| `kiri-dock-show-background-apps`  | `"true"` / `"false"`             | `"true"`      | Keep apps in the dock after they close to the system tray. When disabled, unpinned tray-only apps disappear and pinned apps lose their gray dot.                                 |
| `kiri-dock-icon-only`             | `"true"` / `"false"`             | `"false"`     | Minimal icon-only style (no background/padding around icons).                                                                                                                    |
| `kiri-dock-icon-size`             | logical px `"24"`–`"56"`         | `"34"`        | Size of app icons in the dock, in 2px steps (other values snap to the nearest step). Tiles, the pill, dividers and the fixed-mode reserved strip grow with it (the pill is the icon plus 28px tall). Icons are never stretched past the pixels Windows has for them. |
| `kiri-dock-separator-enabled`     | `"true"` / `"false"`             | `"true"`      | Show a divider between pinned and unpinned dock apps when unpinned apps are present. Unpinned apps remain on the right when disabled.                                            |
| `kiri-start-icon`                 | icon key / `custom:<data URI>`   | `"default"`   | Start button icon: `default` (the Kiri mark), `windows`, or `custom:` followed by an uploaded image's data URI. The old `kiri-colorful`, `kiri-golden` and `kiri-biscuit` values show the default.                               |
| `kiri-dock-task-view`             | `"true"` / `"false"`             | `"false"`     | Show a Task View button beside Start that opens Task View, like the taskbar's. Right-click it to hide it again.                                                                  |
| `kiri-dock-adaptive`              | `"true"` / `"false"`             | `"false"`     | Fixed dock only. Stretch the dock to full width like a traditional taskbar while a window is maximized, and contract back when it's restored.                                    |
| `kiri-start-menu-enabled`         | `"true"` / `"false"`             | `"true"`      | While the dock replaces the taskbar, the dock's Start button and a lone Win key press open Kiri's own minimal Start menu (search, a configurable Pinned tab, All apps, power); the dock stays visible while it is open instead of the native one. |
| `kiri-start-all-view`             | `"list"` / `"grid"`              | `"list"`      | How the Start menu's All apps tab shows every app: a list with letter headings (a heading opens a letter picker), or a grid of icons. Search results are always a list. |
| `kiri-start-folders`              | `"true"` / `"false"`             | `"true"`      | In the All apps list, apps in a Start menu folder (a subfolder of `Start Menu\Programs`, such as AutoHotkey) are grouped in that folder, which opens in place. A folder with a single app shows the app on its own. Not used by the grid. |
| `kiri-start-show-shortcuts`       | `"true"` / `"false"`             | `"true"`      | Shortcuts (see `docs/SHORTCUTS.md`) are listed among the apps in the Start menu and found by its search. Each shortcut's own `showInStart` still applies. |
| `kiri-run-dialog-enabled`         | `"true"` / `"false"`             | `"true"`      | While the dock replaces the taskbar, Win+R opens Kiri's Run box instead of the Windows one. It runs the same commands (programs, paths, `%variables%`, URLs, `shell:` folders, Ctrl+Shift+Enter as administrator) and shares the Windows Run history. Win+R stays native while an elevated app is in front, and does nothing when the `NoRun` policy is set. |
| `kiri-start-pinned`               | JSON array                       | dock pins     | Entries of the Start menu's Pinned tab, in order: apps (`{"name":"Notepad","path":"C:\\Windows\\notepad.exe"}`) and folders (`{"folder":{"name":"Tools","apps":[…apps…]}}`). Set from the menu: right-click to pin, move or file an app; drag a pinned app or folder between two tiles to reorder it (also inside an open folder), or a pinned app onto another app or folder to group them. A folder left with one app becomes that app. Until it is first saved, the dock's pinned apps are shown. |
| `kiri-dock-win-number-enabled`    | `"true"` / `"false"`             | `"true"`      | When the taskbar is replaced, Win+1 through Win+9 activate the matching pinned dock app (focus/minimize if running, launch otherwise) instead of the native taskbar slots.       |
| `kiri-dock-extras-position`       | `"off"` / `"left"` / `"right"`   | `"off"`       | Show a dock extras section with drives, folders and the Recycle Bin beside the app icons, on the left or right side of the dock.                                                 |
| `kiri-dock-extras-drives`         | `"true"` / `"false"`             | `"true"`      | Show fixed, removable (with media) and connected mapped network drives in the dock extras. Empty card readers and unloaded discs are hidden.                                     |
| `kiri-dock-extras-hidden-drives`  | comma-separated letters          | `""`          | Drives left out of the dock extras, e.g. `"D,E"`. Drives not listed appear, including newly connected ones. Right-clicking a drive and choosing Remove from Dock adds it here. |
| `kiri-dock-extras-recycle-bin`    | `"true"` / `"false"`             | `"true"`      | Show the Recycle Bin in the dock extras. The icon reflects whether the bin holds anything.                                                                                       |
| `kiri-dock-extras-folders`        | comma-separated ids              | `"downloads"` | Known folders in the dock extras: any of `desktop`, `downloads`, `documents`, `pictures`, `music`, `videos`, or `"none"` for no folders.                                         |
| `kiri-dock-extras-custom-folders` | JSON array                       | `"[]"`        | User-added folders, e.g. `[{"name":"Projects","path":"D:\\Projects"}]`. Folders that no longer exist are skipped until they return.                                              |

### Notch

| Key                      | Type                             | Default   | Description                                                                                                                    |
| ------------------------ | -------------------------------- | --------- | ------------------------------------------------------------------------------------------------------------------------------ |
| `kiri-notch-mode`       | `"fixed"` / `"smart"` / `"peek"` | `"fixed"` | Notch (top bar) visibility behavior. Same modes as dock. **peek** shows the notch briefly on media events and notifications.   |
| `kiri-notch-edge-delay` | milliseconds `"0"`–`"2000"`      | `"200"`   | In smart/peek mode, how long the cursor must rest against the top screen edge before the notch peeks. `"0"` reveals instantly. |

### Weather

| Key                              | Type                         | Default     | Description                                                                        |
| -------------------------------- | ---------------------------- | ----------- | ---------------------------------------------------------------------------------- |
| `kiri-weather-enabled`          | `"true"` / `"false"`         | `"true"`    | Show weather widget in the notch status bar.                                       |
| `kiri-weather-city`             | string                       | `""`        | Manually set city name for weather. Empty string = auto-detect via IP geolocation. |
| `kiri-weather-lat`              | number string                | (auto)      | Latitude coordinate for weather. Set automatically when a city is selected.        |
| `kiri-weather-lon`              | number string                | (auto)      | Longitude coordinate for weather. Set automatically when a city is selected.       |
| `kiri-weather-cached-temp`      | number string                | (none)      | Cached temperature value shown before next API fetch.                              |
| `kiri-weather-cached-condition` | string                       | (none)      | Cached weather condition text (e.g. "Partly Cloudy").                              |
| `kiri-temp-unit`                | `"celsius"` / `"fahrenheit"` | `"celsius"` | Temperature display unit.                                                          |

### Modules

| Key                         | Type                              | Default  | Description                                                                                              |
| --------------------------- | --------------------------------- | -------- | -------------------------------------------------------------------------------------------------------- |
| `kiri-calendar-enabled`    | `"true"` / `"false"`              | `"true"` | Enable calendar/timer mode in the notch.                                                                 |
| `kiri-calendar-monday-first` | `"true"` / `"false"` | `"false"` | Start calendar weeks on Monday; Sunday remains the default. Grid padding and notch height follow this setting. |
| `kiri-notch-command-center-enabled` | `"true"` / `"false"` | `"true"` | Show the Command Center panel in the notch. |
| `kiri-notch-devices-enabled` | `"true"` / `"false"` | `"false"` | Show the Connected devices panel in the notch. Settings keeps at least one of the panels (calendar, Command Center, System, Connected devices) on; if all are off, the notch shows Command Center. |
| `kiri-notch-system-enabled` | `"true"` / `"false"` | `"false"` | Show the System panel (live CPU, memory, storage, network, and GPU). CPU, memory, storage and network status widgets open it. |
| `kiri-music-mode-enabled`  | `"true"` / `"false"`              | `"true"` | Enable interactive music media widget.                                                                   |
| `kiri-music-compact-notch` | `"true"` / `"false"`              | `"true"` | Show compact music display (visualizer + artwork) in collapsed notch.                                    |
| `kiri-notch-remember-panel` | `"true"` / `"false"` | `"true"` | Click opens the last-used panel when on; when off, click opens `kiri-notch-default-panel`. |
| `kiri-notch-default-panel` | `"calendar"` / `"command-center"` / `"devices"` / `"system"` | `"calendar"` | Fixed panel opened on click when panel memory is off. If that panel is turned off, the first panel that's on opens instead. |
| `kiri-notch-last-panel`    | `"calendar"` / `"command-center"` / `"devices"` / `"system"` | (unset)  | Last panel the notch was left on, saved by Kiri while panel memory is on. |
| `kiri-notch-click-to-open` | `"true"` / `"false"` | (legacy) | Old setting read only when `kiri-notch-remember-panel` is absent; `"false"` now selects fixed-panel behavior. |
| `kiri-device-looks` | JSON object, device name → `"headphones"` / `"round-buds"` / `"stem-buds"` / `"neckband"` / `"speaker"` for Bluetooth audio; `"headphones-wired"` / `"earbuds-usbc"` / `"earbuds-jack"` / `"speaker"` / `"microphone"` for wired and USB audio | (unset) | The drawing an audio device's connection popup uses, picked under "Looks like" in the notch's Connected devices panel (or, for Bluetooth, its Bluetooth view). Devices without a pick are guessed from their name and class. |

### Shelf

| Key                   | Type                 | Default   | Description                                                                                                    |
| --------------------- | -------------------- | --------- | -------------------------------------------------------------------------------------------------------------- |
| `kiri-shelf-persist` | `"true"` / `"false"` | `"false"` | Keep notch shelf items across restarts. Off = items are cleared when Kiri closes. Max 10 items, newest first. |

### Music Appearance

| Key                                | Type                      | Default     | Description                                                                                     |
| ---------------------------------- | ------------------------- | ----------- | ----------------------------------------------------------------------------------------------- |
| `kiri-media-layout`               | `"classic"` / `"compact"` | `"classic"` | Expanded player style. **classic** = large album art. **compact** = small thumbnail + controls. |
| `kiri-media-ambience-enabled`     | `"true"` / `"false"`      | `"false"`   | Colored ambient glow behind expanded album art.                                                 |
| `kiri-media-compact-glow-enabled` | `"true"` / `"false"`      | `"false"`   | Glow effect around the collapsed compact thumbnail.                                             |
| `kiri-media-visualizer-enabled`   | `"true"` / `"false"`      | `"true"`    | Audio visualizer bars in music mode. Also accepts `kiri-visualizer-enabled` (legacy alias).    |
| `kiri-media-album-art-enabled`    | `"true"` / `"false"`      | `"true"`    | Show album artwork in the notch music display.                                                  |

### Overlays

| Key                                | Type                 | Default  | Description                                                              |
| ---------------------------------- | -------------------- | -------- | ------------------------------------------------------------------------ |
| `kiri-volume-overlay-enabled`     | `"true"` / `"false"` | `"true"` | Show Kiri volume HUD when volume changes (replaces native Windows OSD). |
| `kiri-volume-edge-enabled`        | `"true"` / `"false"` | `"true"` | Trigger volume HUD by hovering the left screen edge.                     |
| `kiri-brightness-overlay-enabled` | `"true"` / `"false"` | `"true"` | Show Kiri brightness HUD when brightness changes.                       |
| `kiri-brightness-edge-enabled`    | `"true"` / `"false"` | `"true"` | Trigger brightness HUD by hovering the right screen edge.                |

### Hardware modules

Laptop-only features are grouped into modules. Change them with **General → Hardware**.

| Key                       | Type                             | Default  | Description                                                                                                                                              |
| ------------------------- | -------------------------------- | -------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `kiri-module-battery`    | `"auto"` / `"true"` / `"false"` | `"auto"` | Battery status widget, plug/unplug and low-battery pulses, Energy Saver button and its polling. `"auto"` enables it only when Windows reports a system battery. |
| `kiri-module-brightness` | `"auto"` / `"true"` / `"false"` | `"auto"` | Brightness slider, brightness HUD, right-edge hover and the brightness watcher. `"auto"` enables it only for a WMI-dimmable panel (laptops); `"true"` forces it on for DDC/CI monitors. |

### Multiple monitors

| Key                           | Type                 | Default  | Description                                                                                                                  |
| ----------------------------- | -------------------- | -------- | ---------------------------------------------------------------------------------------------------------------------------- |
| `kiri-follow-cursor-monitor` | `"true"` / `"false"` | `"true"` | The notch, dock and HUDs move to the monitor the pointer rests on (after ~0.4 s, never mid-drag). `"false"` keeps them on the primary monitor. |

### Appearance

`kiri-edge-shine-enabled` (`"true"` / `"false"`, default `"true"`) controls the reflective hairline around both the dock and notch. Change it with **Appearance → Display → Edge shine**; it applies immediately to both windows.

| Key                      | Type                                             | Default     | Description                                                                                                                                                 |
| ------------------------ | ------------------------------------------------ | ----------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `kiri-theme-mode`       | `"dark"` / `"light"` / `"custom"` / `"adaptive"` | `"dark"`    | Theme mode. **dark** = dark translucent. **light** = light translucent. **custom** = user-picked color. **adaptive** = follows Windows system accent color. |
| `kiri-theme-color`      | hex string                                       | `"#007aff"` | Custom theme color (used in `custom` and `adaptive` modes).                                                                                                 |
| `kiri-theme-opacity`    | float string                                     | `"0.80"`    | Background opacity (0.1 to 1.0).                                                                                                                            |
| `kiri-theme-saturation` | float string                                     | `"0.50"`    | Color saturation for custom/adaptive themes (0.0 to 1.0).                                                                                                   |
| `kiri-theme-brightness` | float string                                     | `"0.15"`    | Background brightness for custom/adaptive themes (0.0 to 1.0).                                                                                              |
| `kiri-corners-enabled`  | `"true"` / `"false"`                             | `"false"`   | Render rounded screen corner overlays on top edges.                                                                                                         |

### Status Widgets

| Key                    | Type        | Default                                    | Description                                                                                                 |
| ---------------------- | ----------- | ------------------------------------------ | ----------------------------------------------------------------------------------------------------------- |
| `kiri-status-widgets` | JSON string | `{"left":["weather"],"right":["battery"]}` | Widget layout in collapsed notch. Available: `"weather"`, `"battery"`, `"cpu"`, `"ram"`, `"disk"`, `"net"`. |

Example:

```json
{
	"kiri-status-widgets": "{\"left\":[\"cpu\",\"ram\"],\"right\":[\"battery\",\"net\"]}"
}
```

### System

| Key                            | Type                 | Default   | Description                                                                                          |
| ------------------------------ | -------------------- | --------- | ---------------------------------------------------------------------------------------------------- |
| `kiri-scale`                  | float string         | `"1.0"`   | UI scale factor (0.8 to 1.3). Changing this re-registers AppBars to resize the reserved screen area. |
| `kiri-low-battery-threshold`  | integer string       | `"20"`    | Battery percentage that triggers the low-battery alert pulse (5 to 50, step 5).                      |
| `kiri-auto-update`            | `"true"` / `"false"` | `"false"` | Check for and download updates automatically on startup.                                             |
| `kiri-show-update-indicator`  | `"true"` / `"false"` | `"true"`  | Show a green dot on the notch when an update is available.                                           |
| `kiri-announcement-dismissed` | announcement id      | `""`      | ID of the last dismissed in-app announcement (published via `windows/public/announcements.json` in kiri-web).    |
| `kiri-time-format-24h`        | `"true"` / `"false"` | `"false"` | Use 24-hour clock format in the notch. When `"false"`, displays 12-hour format with AM/PM.           |

### Internal (Do Not Edit Manually)

| Key                 | Type     | Description                                                                           |
| ------------------- | -------- | ------------------------------------------------------------------------------------- |
| `kiri-first-run`   | sentinel | Set to `"done"` after first launch. Triggers splash screen if absent.                 |
| `kiri-app-version` | string   | Last known app version. If it differs from current, splash screen is shown on update. |

## Event System

Kiri uses two Tauri events for settings synchronization:

### `settings-changed`

- **Emitted by:** `save_setting` command (frontend or backend)
- **Payload:** `{ "key": "kiri-...", "value": ... }`
- **Purpose:** Broadcasts changes made through the Kiri UI to all windows
- **Key format:** Kiri-prefixed keys as-is (e.g. `"kiri-dock-mode"`)

### `settings-external-changed`

- **Emitted by:** File watcher (detects external edits to `settings.json`)
- **Payload:** `{ "key": "kiri-...", "value": ... }` or `{ "key": "kiri-...", "value": null }` for removed keys
- **Purpose:** Broadcasts changes made by external editors (VS Code, notepad, scripts)
- **Key format:** Kiri-prefixed keys as-is
- **Behavior:** Also syncs values to `localStorage` for instant frontend reads

### Flow

```
External editor saves settings.json
    ↓
File watcher detects change (ReadDirectoryChangesW)
    ↓
Diffs against SETTINGS_CACHE
    ↓
Emits settings-external-changed for each changed/removed key
    ↓
useSettingsSync hook updates React state + localStorage
    ↓
useSettingsSync hook updates React state
    ↓
UI re-renders with new values
```

## Example: Changing Dock Mode via Script

```powershell
# PowerShell: switch dock to smart mode
$json = Get-Content "$env:APPDATA\kiri\settings.json" | ConvertFrom-Json
$json.'kiri-dock-mode' = 'smart'
$json | ConvertTo-Json | Set-Content "$env:APPDATA\kiri\settings.json"
```

```python
# Python: disable dock
import json, os
path = os.path.join(os.environ['APPDATA'], 'kiri', 'settings.json')
with open(path) as f: settings = json.load(f)
settings['kiri-dock-enabled'] = 'false'
with open(path, 'w') as f: json.dump(settings, f)
```

## Notes

- All boolean values are strings (`"true"` / `"false"`) for consistency with `localStorage`.
- The `useSettingsSync` hook auto-converts `"true"` / `"false"` strings to booleans.
- `auto-hide` mode values in `kiri-dock-mode` and `kiri-notch-mode` are legacy aliases for `smart` — they are mapped automatically.
- Changing `kiri-scale` or `kiri-dock-icon-size` triggers AppBar re-registration to adjust reserved screen space.
- Settings → General → Reset to Defaults removes every `kiri-` key from `settings.json` and `localStorage` (except the `kiri-first-run` / `kiri-app-version` lifecycle sentinels), then restarts Kiri. Pinned apps (`pinned_apps.json`) and uploaded icons (`custom_icons/`) are preserved.
- Theme changes (`kiri-theme-*`) are applied by reading all theme values from `localStorage` and calling `applyTheme()` — the theme system depends on all five theme keys being in sync.
