# Tray integration

While Kiri hides the Windows taskbar, the icons of the notification area are still needed. Kiri doesn't host them: they stay in Explorer, and Kiri lists them and presses them there.

## Code

All in `native/crates/kiri-platform/src/`:

| Path | Contents |
| --- | --- |
| `tray.rs` | Public API |
| `tray/roster.rs` | Which icons exist |
| `tray/exposure.rs` | Temporarily exposing the hidden taskbar |
| `tray/explorer.rs`, `tray/labels.rs` | Pressing an icon on Windows 11 |
| `tray/classic.rs`, `tray/classic/toolbar.rs` | Windows 10 |
| `tray/follow_up.rs`, `tray/menu.rs` | What happens after a click or a menu |
| `taskbar.rs`, `taskbar/` | Hiding and restoring the taskbar |
| `app_tray.rs` | Kiri's own tray icon, unrelated to the above |

The API is `get_tray_apps` (changes nothing on screen), `open_tray_app`, `show_tray_context_menu`, `wait_for_interaction_end` and `resolve_path`.

## Listing icons

Results are grouped by executable path (ignoring case) and sorted. Kiri's own icon and icons hosted by `explorer.exe` are left out.

**Windows 10** is detected by the toolbar under `Shell_TrayWnd`. Kiri reads the buttons of that toolbar and of the overflow toolbar with `TB_*` messages, using memory allocated in Explorer. Messages time out after 500 ms; if one goes unanswered, the remote buffer is deliberately not freed, because Explorer may still write to it.

**Windows 11** has no toolbar to read. Kiri reads `HKCU\Control Panel\NotifyIconSettings`, which gives each icon's executable, identity, first tooltip and whether it is promoted to the taskbar. Windows never cleans this list, so an icon counts only if its executable has windows (top-level or message-only) and `Shell_NotifyIconGetRect` returns a rectangle for it. Explorer's `UIOrderList` gives the order.

## Using an icon

### One at a time

Only one interaction runs at once. A second gets "Another tray icon is being opened."

### Exposing the taskbar

Explorer's controls can't be pressed on a hidden window. When Kiri is hiding the taskbar, it makes the taskbar layered, click-through and almost fully transparent (alpha 1, because at 0 UI Automation can drop controls), moves it back to its corner and shows it without activating it. No AppBar message is sent. Afterwards it closes the overflow if it opened it, hides the taskbar again with its previous style and position, and checks the result. It doesn't hide it again if Kiri is shutting down, the dock was disabled or the taskbar is no longer meant to be hidden.

### Pressing

- **Windows 10:** left or right button messages posted to the toolbar. Icons whose owner is gone are skipped.
- **Windows 11:** UI Automation. A promoted icon is the only button at its rectangle on the taskbar. For an overflow icon, Kiri opens the overflow and matches the icon by order and label: by position when the order is known, the counts are equal and no label contradicts it; otherwise by name (executable, description, installed app name or tooltip). **Failing to find an icon is acceptable; pressing another app's icon is not.** A left click uses the Invoke pattern, a menu `ShowContextMenu`. Button names are translated, so controls are identified only by automation id and class.

Kiri calls `AllowSetForegroundWindow` first, so the app may take the foreground.

### After a click

Many apps don't bring their window forward when driven this way. Kiri waits up to 1.2 s:

1. If the app is already in front, nothing more is done.
2. A main window that has just appeared is raised.
3. Otherwise, if something else new appeared (a flyout), it is left alone.
4. Otherwise the topmost visible main window is raised.
5. Otherwise, if there was a visible one before the click, the click hid it and it stays hidden.
6. Otherwise the largest hidden main window is raised.

An app's windows are those of the same executable or of one in its folder or below (the folder rule doesn't apply to Program Files roots, drive roots or the Windows folder). Kiri never double-clicks.

### After a right click

Kiri waits up to 1.2 s for the app's menu, moves it next to the pointer inside the monitor (downwards in the upper half; upwards in the lower half, clear of the dock), keeps it there if the app moves it, and waits up to 60 s for it to close. The taskbar is hidden again before that wait.

## Failures

`open_tray_app` tries each icon of the app. If all fail, it raises an existing window or launches the executable, and reports success. It doesn't do this with an empty path, for `explorer.exe` or during shutdown.

A failed menu returns an error to show the user, such as "This tray icon is no longer running.", "The Windows taskbar is not available." or "Windows' hidden tray icons could not be opened."

Explorer can hang. A hung taskbar is not exposed or touched, UI Automation calls have timeouts, and toolbar messages use `SendMessageTimeoutW`.

## Where the icons show

- **Dock:** an app's icon is shown while the app is pinned or has had a window since its icon appeared. Clicking a tray-only app activates its icon, and the dock's context menu offers its tray menu.
- **Dock settings:** `kiri-dock-show-background-apps`, `kiri-dock-show-hidden-icons` and `kiri-dock-hidden-background-paths` filter unpinned background apps ([SETTINGS.md](SETTINGS.md)). Pins always show.
- **Hidden icons button:** lists the icons that no dock item carries.
- **Notch:** the Background apps panel reads every 3 s while shown. A click activates and closes the notch; a right click opens the menu.

There is no notification of tray changes. The dock refreshes when windows change and every 10 s, so a new icon can take a moment.

## Limits

- Kiri depends on undocumented details of Explorer: registry values, control ids, class names. A Windows update can break listing or pressing.
- On Windows 11 the tooltip is the one the app first registered, not the current one.
- There is no double click, and no balloon notification handling or live icon updates.
- An icon that can't be matched with certainty isn't pressed.

## Hiding and restoring the taskbar

Before changing anything, Kiri durably writes `%APPDATA%\com.unaimedina.kiri\taskbar_hidden.flag` with the auto-hide state, its process id and every taskbar's position. It then sets auto-hide, hides every taskbar (primary and secondary) and moves them off screen. It keeps them hidden on window events, display changes and a 150 ms loop that also notices a new Explorer.

It doesn't hide when the dock is off, Kiri is shutting down, a tray interaction is running, Explorer is hung, no watchdog could start, or the marker belongs to another running Kiri.

Restoring puts back the saved state and positions, shows the taskbars and verifies them. The marker is removed only once verified, so restoring can be repeated.

On exit Kiri marks itself as shutting down, releases its AppBars, waits for a tray interaction (300 ms) and restores. This covers Quit, Restart and reset, the installer's `--quit` and `--before-uninstall`, updates, sign out, panics and Ctrl+C. A separate watchdog process restores the taskbar if Kiri dies without saying so, and the next start restores it from the marker.

## Invariants for contributors

1. When in doubt, the taskbar is visible.
2. Write the marker before touching the taskbar, and remove it only after a verified restore.
3. Keep the marker's format: other versions of Kiri and the watchdog read it.
4. Every new exit or restart path goes through `shell::prepare_exit`, which restores the taskbar and releases the AppBars.
5. Touch an exposed taskbar only through the exposure in `tray/exposure.rs`, so dropping it restores the taskbar.
6. Set the shutdown flag first, and never hide the taskbar once it is set.
7. Never press an icon on a guess.
8. Never block on Explorer without a timeout.
9. Identify Explorer's controls by id and class, never by their translated names.

Test by hand with [docs/TRAY_TESTING.md](docs/TRAY_TESTING.md).
