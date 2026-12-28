# Changelog

All notable changes to Kiri. Versions follow [Semantic Versioning](https://semver.org/)
and are tagged `kiri-v<version>`. Kiri stays below 1.0 while the native rewrite matures.

New sections are generated from conventional commits with `bun run changelog --release <x.y.z>`;
the Release workflow adds them automatically when it publishes a version.

## 1.5.0 - 2026-12-28

### Features

- **start:** fade Start and the Run box in and out
- **settings:** bring each page in softly
- **dock:** glide instead of jumping

## 1.4.0 - 2026-12-28

### Features

- **run:** make the Run box a single field
- **dock:** add an optional Show desktop button

### Fixes

- **start:** open only Kiri's menu over Task Manager
- **start:** let go of the keys typed for a Windows shortcut
- **start:** keep the Win key from opening the wrong menu

## 1.3.0 - 2026-12-25

### Features

- **dock:** mark which browser profile each item is

## 1.2.0 - 2026-12-25

### Features

- **dock:** show one item for each browser profile
- **onboarding:** give the setup tour a new outline
- **i18n:** complete the translations and preview them in any language
- **i18n:** rewrite the app's texts and their translations
- draw the devices anew
- remove the agent integrations

### Fixes

- **dock:** close a stuck preview from what is true now
- **dock:** bring windows to the front more reliably
- **dock:** ask again for an icon that Windows doesn't have ready
- **start:** open Kiri's Start menu when Windows opens its own
- **updater:** keep local builds from replacing themselves with a release
- always give the taskbar back
- never leave the Windows key stuck
- **dock:** activate windows with the attach-input fallback and owned dialogs

### Other

- simplify the last short helpers and refresh their tests
- join the taskbar, tray and monitor modules
- rewrite the shelf, calendar, timer and player panels
- split the notch into small decisions with tests
- match dock pins and windows more precisely
- steadier overlays, welcome tour and settings
- follow windows and monitors with less work
- make settings, media and updates sturdier
- reach the tray icons more safely
- remove the old Tauri app

## 1.1.2 - 2026-12-21

### Fixes

- **start:** open Kiri's Start menu when the Win key reaches Windows

## 1.1.1 - 2026-12-21

### Other

- **notch:** stop rebuilding every window while music plays

## 1.1.0 - 2026-12-21

### Features

- **notch:** regroup the Command Center into iOS-style modules
- **dock:** bring back the floating centred pill
- **settings:** port the settings window and onboarding to Rune
- **overlay:** port the volume and brightness HUDs, splash and Run window to Rune
- **notch:** port the quick panels and the file shelf to Rune
- **dock:** redesign the dock on Rune
- **notch:** port Now Playing, controls, calendar and agents panels to Rune
- **start:** port the Start menu to Rune
- **notch:** port the notch to Rune

### Fixes

- **notch:** never run system calls from tests
- **dock:** the Start button closes an open Start menu instead of reopening it
- **notch:** keep the notch open when a panel switch shrinks it, and fit the player
- **start:** rename a pinned folder by double-clicking its name
- **notch:** build the quick panels' sample data only in debug builds

### Other

- **native:** hand idle memory back to Windows after Kiri settles
- **native:** delete the GPUI crate kept as reference during the port
- **native:** drop the crate-wide dead_code allow
- **native:** move clock and chime calls into kiri-platform, place Start exactly across DPI
- **native:** move the UI to Rune, foundation

## 1.0.0 - 2026-12-20

### Features

- **start:** drag to reorder pinned apps and folders

### Fixes

- **i18n:** translate the missing messages in every language
- **start:** open the Start menu on the primary monitor from the Win key
- **start:** wrap pinned tile names to two lines

## 0.11.0 - 2026-12-19

### Features

- **start:** app actions in the context menu and pinned folders

## 0.10.0 - 2026-12-19

### Features

- support Windows 10 tray icons and backdrop fallback

## 0.9.2 - 2026-12-19

### Fixes

- **start:** make All apps list rows fill the menu width

## 0.9.1 - 2026-12-19

### Fixes

- **start:** span All apps row highlight across the full menu width

## 0.9.0 - 2026-12-19

### Features

- **start:** list All apps with folders and add a Start menu settings tab

## 0.8.1 - 2026-12-19

### Fixes

- **shortcuts:** run without confirmation prompts

## 0.8.0 - 2026-12-19

### Features

- **shortcuts:** run named lists of actions from a hotkey, Start or Settings

## 0.7.0 - 2026-12-19

### Features

- **notch:** choose which media session the Music panel shows and controls

## 0.6.0 - 2026-12-18

### Features

- **run:** replace the Win+R Run box with Kiri's own

### Fixes

- **start:** keep Windows Tools, uninstallers and help files out of All apps

## 0.5.1 - 2026-12-18

### Fixes

- **native:** stop the agent session list from crashing on click

## 0.5.0 - 2026-12-18

### Features

- **installer:** add a per-user MSI installer
- **native:** update MSI installs through the MSI and quit on the installer's request

### Fixes

- **native:** restore the taskbar when Kiri is killed from Task Manager

## 0.4.0 - 2026-12-18

### Features

- **native:** show the release notes of an available update

### Fixes

- **i18n:** put the update card strings under notch and test native keys

## 0.3.0 - 2026-12-18

### Features

- **native:** add a dock icon size setting and draw icons pixel-sharp

### Fixes

- **native:** extract large app icons instead of 32 px ones
- **native:** open tray apps even when their tray icon can't be identified

## 0.2.0 - 2026-12-18

### Features

- **native:** install updates from GitHub releases

## 0.1.0 - 2026-12-18

First Kiri version. The shell runs on the native GPUI app in `native/`.

### Features

- New name and rewritten UI copy in every catalog, a new
  mark (a small mist cloud) and regenerated app icons, used in onboarding, the splash,
  About and the Start button.
- New visual language shared by every surface: design tokens, a common material, glyphs
  and calmer motion. The shell surfaces are quieter overall.
- The notch is now a tab hanging from the top edge, and its panels use Kiri's controls and
  type. It stays neutral behind album art.
- The dock is now a tab rising from the bottom edge; the volume and brightness HUDs are
  tabs on the side edges.
- The Start menu uses Kiri's radii, material and rise animation. All apps gains filters
  and an A-Z index.
- New background apps panel in the notch.
- Redesigned Settings window with flatter shared controls, a sidebar with search and a
  breadcrumb, and logo and previews that match the rest of the shell.
- Onboarding and the splash use Kiri's material, logo and controls; the splash animates
  the mark's tabs.
- The timer's large figures use Segoe UI Variable Display.

- Settings live in `%APPDATA%\com.unaimedina.kiri` with `kiri-` keys, the binary is
  `kiri.exe` and autostart registers as `Kiri`. Data from earlier builds (settings, pins,
  custom icons, shelf, onboarding and agent files) is copied over on first start without
  changing the original. Turn on Start with Windows once more to refresh the autostart
  entry.

### Fixes

- The Start menu opens on a single Win press and receives keyboard focus, not just
  activation.
- The notch stays open while the cursor is still over it.
- Background apps in the notch open their app when clicked.
- The Settings close button is clickable again.
- Settings spacing sits on the 4 px grid throughout.
- Strings that were still hard-coded are now localized.
