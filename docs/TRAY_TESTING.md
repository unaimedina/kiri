# Manual tests: tray, taskbar and exit

Automated tests can't drive Explorer, so check these by hand after changing tray, taskbar or exit code. Background: [TRAY_INTEGRATION.md](../TRAY_INTEGRATION.md).

## Setup

- Use a release build or an installed `kiri.exe`. A `KIRI_INSTANCE` instance never hides the taskbar.
- Note whether the Windows taskbar is set to auto-hide. Run the restore tests with it both on and off.
- Have running: an app with a promoted tray icon, one with an overflow icon, one with several icons, and one that closes to the tray.
- Repeat on Windows 10 and Windows 11 if both paths changed.

**"Restored"** below means: the taskbar is back on every monitor with your own auto-hide setting, the Win key opens the Windows Start menu, the Windows volume flyout works, the watchdog process has exited, `taskbar_hidden.flag` is gone and no screen space stays reserved.

## Tray icons

- [ ] Promoted and overflow apps appear; Kiri's own icon doesn't.
- [ ] Clicking a tray-only app in the dock brings its window forward, for promoted and overflow icons.
- [ ] Clicking an app whose window is visible behind others raises it.
- [ ] An icon that opens a flyout: the flyout stays.
- [ ] The tray menu from the dock's context menu belongs to the right app, for each icon of a multi-icon app.
- [ ] The menu appears inside the screen with the pointer in the upper half and in the lower half.
- [ ] The hidden icons button (`kiri-dock-show-hidden-icons`) opens, and click and right click work there.
- [ ] The notch's Background apps panel does the same.
- [ ] Two quick interactions: the second is rejected cleanly.
- [ ] After closing an app, its icon disappears within about 10 s.
- [ ] No taskbar flashes on screen or stays clickable during any of the above.

## Taskbar hiding

- [ ] At start the taskbar disappears on every monitor.
- [ ] Restart Explorer: it is hidden again and tray icons still work.
- [ ] Plug and unplug a monitor, and change resolution and scaling: it stays hidden.
- [ ] Turn the dock off: the taskbar is restored. Turn it on: hidden again.

## Exit paths

Each must end **restored**:

- [ ] Quit from Kiri's tray icon.
- [ ] Quit from Settings.
- [ ] Ctrl+C in the console of a debug build run without `KIRI_INSTANCE`.
- [ ] Quit while a tray menu is opening.
- [ ] Uninstall with the MSI while Kiri runs.
- [ ] Sign out, then sign in without Kiri starting.

These restart Kiri, which must hide the taskbar again; quit afterwards and check **restored**:

- [ ] Restart from the tray icon and from Settings.
- [ ] Reset to defaults.
- [ ] Update, from the MSI and from the portable zip.

## Crashes

- [ ] In Task Manager → Details, end only the main `kiri.exe` (not the watchdog): **restored**.
- [ ] End the process tree of Kiri: **restored** (the watchdog runs outside the tree).
- [ ] End both processes: the taskbar stays hidden. Start Kiri, then quit: **restored**.

## Log

After a normal quit, `%LOCALAPPDATA%\com.unaimedina.kiri\diagnostics.log` has a `taskbar_restore` line with `restored=true`.
