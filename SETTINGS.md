# Settings reference

Every key Kiri reads or writes in `settings.json`. Keyboard shortcuts are not stored there; see [docs/SHORTCUTS.md](docs/SHORTCUTS.md).

## The file

`%APPDATA%\com.unaimedina.kiri\settings.json`

It is one flat JSON object. Kiri's keys start with `kiri-` and **every value is a string**, including booleans and numbers:

```json
{
  "kiri-dock-mode": "fixed",
  "kiri-dock-icon-size": "40",
  "kiri-weather-enabled": "false"
}
```

- A missing file or key means the default.
- Keys that don't start with `kiri-` are kept as they are.
- A UTF-8 byte order mark is accepted.
- Kiri rereads the file before saving, so your edits to other keys survive. It rewrites the whole file, keeping the key order but not your formatting.

### Live reload

Kiri watches the file and applies a change about 200 ms after the writing stops. A file that doesn't parse is ignored (it may be half written), and the values in memory stay.

### Invalid values

- **Booleans:** write exactly `"true"` or `"false"`. Other strings are not read the same way everywhere.
- **Other types:** don't write JSON booleans, numbers, arrays or objects. Parts of Kiri treat them as text and parts as missing.
- **Choices and numbers:** each entry below says what an unknown or out-of-range value does.
- **Damaged file at startup:** Kiri runs on defaults. It does not overwrite the file, so saving from the Settings window fails with an error until the file is repaired. Import and reset first copy it to `settings.json.damaged`.

### Import, export and reset

These are in Settings → About → Data.

- **Export** copies the file as it is.
- **Import** (1 MiB at most) replaces all `kiri-` preferences. `kiri-first-run`, `kiri-app-version` and other keys are kept.
- **Restore default settings** removes the preferences, keeps the same entries as import, and restarts Kiri.

### Old keys and values

If Kiri has no `settings.json`, it copies the config folder left by an earlier name of the app. It never overwrites a file and leaves the old folder untouched. Keys with an old prefix are renamed to `kiri-` (an existing `kiri-` key wins), both in the file and in imports.

These old forms are still read:

| Old | Read as |
| --- | --- |
| `"auto-hide"` in `kiri-dock-mode` or `kiri-notch-mode` | `"smart"` |
| `kiri-notch-click-to-open` | `kiri-notch-remember-panel`, when that key is missing |
| `kiri-visualizer-enabled` | `kiri-media-visualizer-enabled`, when that key is missing |
| `"kiri"` or an old preset in `kiri-start-icon` | `"default"` |

## Keys

Grouped as in the Settings window. **No control** means the Settings window has no row for the key.

### General

#### System

| Key | Values | Default | Effect |
| --- | --- | --- | --- |
| `kiri-language` | `system`, `en`, `es`, `it`, `ru`, `fr`, `pt-BR`, `pt-PT` | `system` | Language of Kiri's interface and tray menu (which can also change it). `system` follows the Windows display languages. A region without its own translation uses the base language (`es-MX` → `es`); an unsupported language gets English. |
| `kiri-show-update-indicator` | boolean | `true` | Dot in the notch when an update is available. |
| `kiri-time-format-24h` | boolean | `false` | 24-hour clock. |
| `kiri-low-battery-threshold` | `5`–`50` | `20` | Battery percentage that counts as low. Clamped; not a number gives 20. The row is shown only with the battery module active. |

"Start when I sign in" is in this tab but is not a key: it is the `Kiri` value under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.

#### Hardware

| Key | Values | Default | Effect |
| --- | --- | --- | --- |
| `kiri-follow-cursor-monitor` | boolean | `true` | The notch and dock move to the screen the pointer rests on. |
| `kiri-module-battery` | `auto`, `true`, `false` | `auto` | Battery widget, charging and low battery alerts, Energy saver button. Anything else is `auto`. |
| `kiri-module-brightness` | `auto`, `true`, `false` | `auto` | Brightness slider, overlay and screen-edge control. Anything else is `auto`. |

### Appearance

#### Theme

| Key | Values | Default | Effect |
| --- | --- | --- | --- |
| `kiri-theme-mode` | `dark`, `light`, `custom`, `adaptive` | `dark` | `adaptive` uses the Windows accent colour (dark until it is known). Unknown is `dark`. |
| `kiri-theme-color` | `#rgb` or `#rrggbb` | `#007aff` | Colour of the `custom` theme; its control is shown only then. Invalid gives the default. Picking a colour also writes the two tone keys below. |
| `kiri-theme-opacity` | `0.1`–`1` | `0.8` | Opacity of Kiri's surfaces in every mode. Clamped. |
| `kiri-theme-saturation` | `0`–`1` | `0.5` | Tone of `custom` and `adaptive`. |
| `kiri-theme-brightness` | `0`–`1` | `0.15` | Brightness of `custom` and `adaptive`. Above 0.55 the text turns dark. |

Choosing `adaptive` in Settings writes saturation and brightness taken from the accent.

#### Display

| Key | Values | Default | Effect |
| --- | --- | --- | --- |
| `kiri-edge-shine-enabled` | boolean | `true` | Soft reflections around the dock and notch. |
| `kiri-corners-enabled` | boolean | `false` | Round the top corners of the screen. |
| `kiri-scale` | `0.8`–`1.3` | `1.0` | Size of the interface. Stay in this range: the UI clamps to it, but the reserved screen space and hover areas don't. Not a number gives 1.0. |

### Notch

#### Notch behavior

| Key | Values | Default | Effect |
| --- | --- | --- | --- |
| `kiri-notch-mode` | `fixed`, `smart`, `peek` | `fixed` | Whether the notch stays or hides. Don't use other values: the notch looks fixed but no screen space is reserved for it. |
| `kiri-notch-edge-delay` | ms, `0`–`2000` | `200` | Wait at the screen edge before a hidden notch appears. Clamped. The control goes up to 800 and is shown when the mode isn't `fixed`. |

#### Panels

| Key | Values | Default | Effect |
| --- | --- | --- | --- |
| `kiri-calendar-enabled` | boolean | `true` | Calendar and timer panel. |
| `kiri-calendar-monday-first` | boolean | `false` | Weeks start on Monday. Shown with the calendar on. |
| `kiri-timer-sound-enabled` | boolean | `true` | Sound when a timer ends. Shown with the calendar on. |
| `kiri-notch-command-center-enabled` | boolean | `true` | Command Center panel. |
| `kiri-notch-system-enabled` | boolean | `false` | System panel. |
| `kiri-notch-devices-enabled` | boolean | `false` | Connected devices panel. The Settings window won't turn off the last enabled panel. |
| `kiri-notch-remember-panel` | boolean | `true` | Reopen the last panel. Only `"false"` turns it off. |
| `kiri-notch-default-panel` | `calendar`, `command-center`, `system`, `devices` | `calendar` | Panel to open when not remembering; shown only then. Unknown is `calendar`. |

#### Music

| Key | Values | Default | Effect |
| --- | --- | --- | --- |
| `kiri-music-mode-enabled` | boolean | `true` | Music in the notch. The other options appear under "Music options" when on. |
| `kiri-music-compact-notch` | boolean | `true` | Artwork and visualizer in the collapsed notch. |
| `kiri-media-layout` | `classic`, `compact` | `classic` | Player layout; the Now Playing panel switches it too. Anything else is `classic`. |
| `kiri-media-ambience-enabled` | boolean | `false` | Ambience effect in the player. |
| `kiri-media-compact-glow-enabled` | boolean | `false` | Glow in the compact player. |
| `kiri-media-visualizer-enabled` | boolean | `true` | Audio visualizer. **No control.** |
| `kiri-media-album-art-enabled` | boolean | `true` | Album artwork. **No control.** |

#### Shelf

| Key | Values | Default | Effect |
| --- | --- | --- | --- |
| `kiri-shelf-persist` | boolean | `false` | Keep shelf items after Kiri closes. |

#### Weather

| Key | Values | Default | Effect |
| --- | --- | --- | --- |
| `kiri-weather-enabled` | boolean | `true` | Fetch and show the weather. |
| `kiri-temp-unit` | `celsius`, `fahrenheit` | `celsius` | Temperature unit. |
| `kiri-weather-city` | text | empty | City. With both coordinates below it is the city you picked. Without them it holds the detected city and detection overwrites it, so a name typed into the file alone has no effect. |
| `kiri-weather-lat`, `kiri-weather-lon` | numbers | unset | Written when you pick a suggestion in the city field. Both must be valid numbers. "Clear city" removes all three keys. |

Weather uses these services: ipapi.co and ip-api.com (location by IP), api.open-meteo.com (forecast) and geocoding-api.open-meteo.com (city search).

#### Widgets

| Key | Values | Default | Effect |
| --- | --- | --- | --- |
| `kiri-status-widgets` | JSON text | `{"left":["weather"],"right":["battery"]}` | Widgets on each side of the notch: `weather`, `battery`, `cpu`, `ram`, `disk`, `net`. The Settings window allows two a side. Unknown and repeated ids are dropped; text that doesn't parse gives the default. |

In the file the quotes inside the value are escaped:

```json
"kiri-status-widgets": "{\"left\":[\"weather\"],\"right\":[\"cpu\",\"ram\"]}"
```

The other keys that hold JSON are written the same way.

### Dock

The other rows of this tab are shown only with the dock on.

| Key | Values | Default | Effect |
| --- | --- | --- | --- |
| `kiri-dock-enabled` | boolean | `true` | Kiri's dock replaces the Windows taskbar. Anything but `"true"` keeps the Windows taskbar. |
| `kiri-dock-mode` | `smart`, `fixed`, `peek` | `smart` | Whether the dock stays or hides. Unknown is `smart`. |
| `kiri-dock-edge-delay` | ms, `0`–`2000` | `200` | Wait before a hidden dock appears. Clamped; the control goes up to 800 and is shown when the mode isn't `fixed`. |
| `kiri-dock-icon-size` | `24`–`56`, even | `34` | Snaps to the nearest step. Not a number gives 34. |
| `kiri-dock-preview-enabled` | boolean | `true` | Window thumbnails on hover. |
| `kiri-dock-show-background-apps` | boolean | `true` | Keep apps in the dock when they close to the tray. |
| `kiri-dock-show-hidden-icons` | boolean | `false` | Button that opens the hidden tray icons; unpinned background apps move there. |
| `kiri-dock-hidden-background-paths` | JSON array of exe paths | `[]` | Apps not shown in the dock while they are only in the tray. Paths ignore case. **No control**; set from the dock's context menu. |
| `kiri-dock-icon-only` | boolean | `false` | Icon-only dock style. |
| `kiri-dock-separator-enabled` | boolean | `true` | Divider before unpinned apps. |
| `kiri-dock-task-view` | boolean | `false` | Task View button. Its context menu can remove it. |
| `kiri-dock-show-desktop` | boolean | `false` | Show desktop button at the end of the dock; a second click brings the windows back. Its context menu can remove it. |
| `kiri-dock-adaptive` | boolean | `false` | Stretch a fixed dock to full width when a window is maximized. Shown only in `fixed` mode. |
| `kiri-run-dialog-enabled` | boolean | `true` | Win+R opens Kiri's Run box, unless Windows policy disables Run. |
| `kiri-dock-win-number-enabled` | boolean | `true` | Win+1 to Win+9 act on dock apps. |
| `kiri-dock-extras-position` | `off`, `left`, `right` | `off` | Where the folders and drives section goes. Anything else is `off`. |
| `kiri-dock-extras-drives` | boolean | `true` | Show drives. |
| `kiri-dock-extras-hidden-drives` | letters, e.g. `D,E` | empty | Drives to leave out. |
| `kiri-dock-extras-recycle-bin` | boolean | `true` | Show the Recycle Bin. |
| `kiri-dock-extras-folders` | `desktop`, `downloads`, `documents`, `pictures`, `music`, `videos`, comma separated; or `none` | `downloads` | Known folders to show. |
| `kiri-dock-extras-custom-folders` | JSON array of `{"name","path"}` | `[]` | Your own folders. |

### Start menu

| Key | Values | Default | Effect |
| --- | --- | --- | --- |
| `kiri-start-menu-enabled` | boolean | `true` | Kiri's Start menu opens from the Start button and the Windows key. |
| `kiri-start-all-view` | `list`, `grid` | `list` | Layout of all apps. Anything else is `list`. |
| `kiri-start-folders` | boolean | `true` | Group apps in folders (list view). |
| `kiri-start-show-shortcuts` | boolean | `true` | Show shortcuts in the Start menu. |
| `kiri-start-icon` | `default`, `windows`, `custom:data:<mime>;base64,<data>` | `default` | Start button icon. A custom image can be PNG, ICO, JPEG, SVG or BMP. The control is shown with the Start menu on. |

### Overlays

| Key | Values | Default | Effect |
| --- | --- | --- | --- |
| `kiri-volume-overlay-enabled` | boolean | `true` | Kiri's volume overlay instead of the Windows one. |
| `kiri-volume-edge-enabled` | boolean | `true` | Volume control on hovering the left screen edge. Shown with the volume overlay on. |
| `kiri-brightness-overlay-enabled` | boolean | `true` | Kiri's brightness overlay. Hidden with the brightness module off. |
| `kiri-brightness-edge-enabled` | boolean | `true` | Brightness control on hovering the right screen edge. |

### Shortcuts

Shortcuts live in `shortcuts.json`, not in `settings.json`: see [docs/SHORTCUTS.md](docs/SHORTCUTS.md).

### About

| Key | Values | Default | Effect |
| --- | --- | --- | --- |
| `kiri-auto-update` | boolean | `false` | Install updates when Kiri starts, for releases at least 24 hours old, at most one attempt in 24 hours, never during setup. Also asked in the [setup guide](docs/ONBOARDING.md). |

### State with no control

Kiri writes these as you use it.

| Key | Values | Default | Holds |
| --- | --- | --- | --- |
| `kiri-notch-last-panel` | `calendar`, `command-center`, `system`, `devices` | unset | Panel open last time. |
| `kiri-timer-last-duration` | seconds, `1`–`10800` | `1500` | Last timer length. |
| `kiri-weather-cached-temp`, `kiri-weather-cached-condition` | text | unset | Last weather fetched. |
| `kiri-start-pinned` | JSON list of `{"name","path"}` or `{"folder":{"name","apps":[…]}}` | the dock pins | Start menu pins, edited in the Start menu. |
| `kiri-device-looks` | JSON object, device name → `stem-buds`, `round-buds`, `headphones`, `neckband`, `speaker`, `headphones-wired`, `earbuds-usbc`, `earbuds-jack` or `microphone` | unset | Drawing chosen with "Looks like" in the Connected devices panel. |
| `kiri-announcement-dismissed` | id | empty | Dismissed announcement. No announcement feed is configured at present. |
| `kiri-first-run`, `kiri-app-version` | text | unset | Old markers, preserved by import and reset and not otherwise read. |

## Other files

In `%APPDATA%\com.unaimedina.kiri\`, except where noted:

| File | Contents |
| --- | --- |
| `settings.json.damaged` | Copy of a damaged settings file, made before import or reset. |
| `pinned_apps.json` | Apps pinned to the dock. |
| `custom_icons\` | Your app icons and their manifest, `custom_icons.json`. |
| `icons_cache_v2.json` | Cached app icons. |
| `shelf.json` | Shelf items, with `kiri-shelf-persist` on. |
| `shortcuts.json` | Keyboard shortcuts ([docs/SHORTCUTS.md](docs/SHORTCUTS.md)). |
| `onboarding.json` | Whether the [setup guide](docs/ONBOARDING.md) was completed. |
| `overlay.json` | What the startup animation has already shown. |
| `update-state.json` | Last update check, dismissed version and release notes. |
| `announcement-cache.json` | Announcement cache, unused without a feed. |
| `taskbar_hidden.flag` | Exists while Kiri hides the Windows taskbar, to restore it after a crash ([details](TRAY_INTEGRATION.md#hiding-and-restoring-the-taskbar)). |
| `agents\` | Left by hooks of Kiri 1.1 and earlier; cleaned up by Kiri. |
| `%LOCALAPPDATA%\com.unaimedina.kiri\diagnostics.log` | Diagnostic log; moves to `diagnostics.log.old` at 1 MiB. |
| `%LOCALAPPDATA%\com.unaimedina.kiri\update-install.log` | Log of a failed MSI update. |
