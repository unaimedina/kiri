<!-- Made from src/i18n/locales/en.json with `bun run i18n:reference`. Changes made here by hand are lost. -->
# Kiri's English texts

These are all the texts Kiri shows, for anyone who wants to translate some of them. Pick an area you know, translate as much or as little as you like, and send it in as described in [Help translate Kiri](../TRANSLATING.md). One area, or just a few phrases, is already a useful contribution.

Translate the right-hand column, **English text**. The **Reference key** on the left only tells us which message you mean, so it stays as it is. Anything in double braces, such as `{{count}}`, is a placeholder that Kiri replaces with a real value: keep it exactly as written, wherever it falls in your sentence.

The headings follow the way the texts are stored, not always the way the screens look, and one message can turn up in several places. Keys that end in `_one` and `_other` belong together: they are the singular and the plural of the same message.

The page is made from [`en.json`](../src/i18n/locales/en.json) and may contain texts that are not in the latest release yet. CI makes sure it matches that file.

## Shared controls

| Reference key | English text |
| --- | --- |
| `common.cancel` | Cancel |
| `common.dismiss` | Dismiss |
| `common.learnMore` | Learn more |
| `common.remove` | Remove |
| `common.swapSide` | Swap side |
| `common.left` | Left |
| `common.right` | Right |
| `common.dropHere` | Drop here |

## Shared controls → Behavior

| Reference key | English text |
| --- | --- |
| `common.behavior.fixed` | Fixed |
| `common.behavior.smart` | Smart |
| `common.behavior.peek` | Peek |

## Shared controls → Media Layout

| Reference key | English text |
| --- | --- |
| `common.mediaLayout.classic` | Classic |
| `common.mediaLayout.compact` | Compact |

## Settings

| Reference key | English text |
| --- | --- |
| `settings.title` | Settings |
| `settings.closeTitle` | Close Settings |
| `settings.couldNotOpen` | Could not open {{url}} |

## Settings → Nav

| Reference key | English text |
| --- | --- |
| `settings.nav.search` | Search settings |
| `settings.nav.clearSearch` | Clear search |
| `settings.nav.noResults` | No results |

## Settings → Nav → Groups

| Reference key | English text |
| --- | --- |
| `settings.nav.groups.app` | App |
| `settings.nav.groups.desktop` | Desktop |
| `settings.nav.groups.more` | More |

## Settings → Tabs

| Reference key | English text |
| --- | --- |
| `settings.tabs.general` | General |
| `settings.tabs.appearance` | Appearance |
| `settings.tabs.notch` | Notch |
| `settings.tabs.dock` | Dock |
| `settings.tabs.startMenu` | Start menu |
| `settings.tabs.overlays` | Overlays |
| `settings.tabs.shortcuts` | Shortcuts |
| `settings.tabs.about` | About |

## Settings → Groups

| Reference key | English text |
| --- | --- |
| `settings.groups.system` | System |
| `settings.groups.app` | App |
| `settings.groups.theme` | Theme |
| `settings.groups.display` | Display |
| `settings.groups.dock` | Dock |
| `settings.groups.startMenu` | Start menu |
| `settings.groups.notch` | Notch |
| `settings.groups.weather` | Weather |
| `settings.groups.widgets` | Widgets |
| `settings.groups.overlays` | Overlays |
| `settings.groups.updates` | Software updates |
| `settings.groups.data` | Data |
| `settings.groups.hardware` | Hardware |

## Settings → Start Menu

| Reference key | English text |
| --- | --- |
| `settings.startMenu.allView` | All apps view |
| `settings.startMenu.allViewDesc` | A list with letter headings, or a grid of icons |
| `settings.startMenu.viewList` | List |
| `settings.startMenu.viewGrid` | Grid |
| `settings.startMenu.folders` | Group in folders |
| `settings.startMenu.foldersDesc` | Keep apps in the folders Windows files them in, like AutoHotkey or EA |
| `settings.startMenu.shortcuts` | Show shortcuts |
| `settings.startMenu.shortcutsDesc` | List your shortcuts among the apps |

## Settings → General

| Reference key | English text |
| --- | --- |
| `settings.general.language` | Language |
| `settings.general.languageDesc` | Display language for Kiri |
| `settings.general.languageSystem` | System default |
| `settings.general.launchAtLogin` | Launch at login |
| `settings.general.launchAtLoginDesc` | Open Kiri when you sign in to Windows |
| `settings.general.updateIndicator` | Update indicator |
| `settings.general.updateIndicatorDesc` | Show a dot in the notch when an update is available |
| `settings.general.time24h` | 24-hour time |
| `settings.general.time24hDesc` | Use a 24-hour clock |
| `settings.general.lowBattery` | Low battery alert |
| `settings.general.lowBatteryDesc` | Alert at {{percent}}% |
| `settings.general.reset` | Reset to defaults |
| `settings.general.resetDesc` | Restore every setting and restart Kiri |
| `settings.general.restart` | Restart Kiri |
| `settings.general.restartDesc` | Reload the notch, dock and overlays |
| `settings.general.quit` | Quit Kiri |
| `settings.general.quitDesc` | Close Kiri and restore the Windows taskbar |
| `settings.general.languageFallbackDesc` | Untranslated text uses English. Community translations may be incomplete. |
| `settings.general.batteryModule` | Battery |
| `settings.general.batteryModuleDesc` | Battery widget, charging and low battery alerts, Energy saver button |
| `settings.general.brightnessModule` | Brightness |
| `settings.general.brightnessModuleDesc` | Brightness slider, HUD and right-edge hover |
| `settings.general.moduleAutoDetected` | Auto (detected) |
| `settings.general.moduleAutoNotDetected` | Auto (not detected) |
| `settings.general.moduleOn` | On |
| `settings.general.moduleOff` | Off |
| `settings.general.followCursorMonitor` | Follow the pointer across screens |
| `settings.general.followCursorMonitorDesc` | The notch and dock move to the screen the pointer rests on |

## Settings → Appearance

| Reference key | English text |
| --- | --- |
| `settings.appearance.themeMode` | Theme |
| `settings.appearance.themeModeDesc` | Colors of the notch, dock and overlays |
| `settings.appearance.themeDark` | Dark (translucent) |
| `settings.appearance.themeLight` | Light (translucent) |
| `settings.appearance.themeCustom` | Custom color |
| `settings.appearance.themeAdaptive` | Windows accent |
| `settings.appearance.customColor` | Theme color |
| `settings.appearance.customColorDesc` | Tints the background of every surface |
| `settings.appearance.opacity` | Background opacity |
| `settings.appearance.opacityDesc` | How see-through surfaces are ({{percent}}%) |
| `settings.appearance.saturation` | Color saturation |
| `settings.appearance.saturationDesc` | How strong the tint is ({{percent}}%) |
| `settings.appearance.brightness` | Background brightness |
| `settings.appearance.brightnessDesc` | How light the background is ({{percent}}%) |
| `settings.appearance.corners` | Screen corners |
| `settings.appearance.cornersDesc` | Round the top corners of the screen |
| `settings.appearance.scale` | Interface scale |
| `settings.appearance.scaleDesc` | Size of the notch, dock and their text ({{percent}}%) |
| `settings.appearance.decreaseScale` | Decrease scale |
| `settings.appearance.increaseScale` | Increase scale |

## Settings → Dock

| Reference key | English text |
| --- | --- |
| `settings.dock.enabled` | Kiri dock |
| `settings.dock.enabledDesc` | Replace the Windows taskbar |
| `settings.dock.behavior` | Behavior |
| `settings.dock.behaviorDesc` | When the dock stays on screen |
| `settings.dock.previews` | App previews |
| `settings.dock.previewsDesc` | Show window thumbnails on hover |
| `settings.dock.showHiddenIcons` | Hidden tray icons |
| `settings.dock.showHiddenIconsDesc` | Add a dock button; unpinned background apps move there |
| `settings.dock.iconOnly` | Icons only |
| `settings.dock.iconOnlyDesc` | No tile behind app icons |
| `settings.dock.iconSize` | Icon size |
| `settings.dock.iconSizeDesc` | App icons are {{size}} px; the dock grows with them |
| `settings.dock.winNumber` | Win+number shortcuts |
| `settings.dock.winNumberDesc` | Open pinned apps with Win+1 through Win+9 |
| `settings.dock.customStartMenu` | Kiri Start menu |
| `settings.dock.customStartMenuDesc` | Open Kiri's Start menu from the Start button and the Win key |
| `settings.dock.runDialog` | Kiri Run box |
| `settings.dock.runDialogDesc` | Open Kiri's Run box with Win+R instead of the Windows one |
| `settings.dock.adaptive` | Adaptive width |
| `settings.dock.adaptiveDesc` | Stretch to full width when a window is maximized |
| `settings.dock.startIcon` | Start button icon |
| `settings.dock.startIconDesc` | The icon on the dock's Start button |
| `settings.dock.startIconCustom` | Custom icon |
| `settings.dock.startIconReset` | Reset to default |
| `settings.dock.iconDefault` | Default |
| `settings.dock.iconWindows` | Windows |

## Settings → Notch

| Reference key | English text |
| --- | --- |
| `settings.notch.behavior` | Notch behavior |
| `settings.notch.behaviorDesc` | When the notch stays on screen |
| `settings.notch.peekDelay` | Peek delay |
| `settings.notch.peekInstant` | Reveal instantly on top edge contact |
| `settings.notch.peekDelayed` | Rest on the top edge for {{ms}}ms to reveal |
| `settings.notch.calendar` | Calendar and timer |
| `settings.notch.calendarDesc` | A month view with a timer beside it |
| `settings.notch.timerSound` | Timer sound |
| `settings.notch.timerSoundDesc` | Play a chime when the timer finishes |
| `settings.notch.music` | Music |
| `settings.notch.musicDesc` | Playback controls while a player is active |
| `settings.notch.compact` | Compact player |
| `settings.notch.compactDesc` | Show artwork and a visualizer while collapsed |
| `settings.notch.mediaLayout` | Player layout |
| `settings.notch.mediaLayoutDesc` | Style of the expanded player |
| `settings.notch.ambience` | Ambient color |
| `settings.notch.ambienceDesc` | Album art color behind the expanded player |
| `settings.notch.compactGlow` | Artwork glow |
| `settings.notch.compactGlowDesc` | Soft light around the collapsed artwork |
| `settings.notch.weather` | Weather |
| `settings.notch.weatherAuto` | Location detected automatically |
| `settings.notch.cityPlaceholder` | City |
| `settings.notch.cityClear` | Clear city |

## Settings → Widgets

| Reference key | English text |
| --- | --- |
| `settings.widgets.weather` | Weather |
| `settings.widgets.battery` | Battery |
| `settings.widgets.cpu` | CPU |
| `settings.widgets.ram` | RAM |
| `settings.widgets.disk` | Disk |
| `settings.widgets.net` | Net |

## Settings → Overlays

| Reference key | English text |
| --- | --- |
| `settings.overlays.volume` | Volume overlay |
| `settings.overlays.volumeDesc` | Show volume changes on the left edge |
| `settings.overlays.volumeEdge` | Show on edge hover |
| `settings.overlays.volumeEdgeDesc` | Hover the left edge to adjust volume |
| `settings.overlays.brightness` | Brightness overlay |
| `settings.overlays.brightnessDesc` | Show brightness changes on the right edge |
| `settings.overlays.brightnessEdge` | Show on edge hover |
| `settings.overlays.brightnessEdgeDesc` | Hover the right edge to adjust brightness |

## Settings → Shortcuts

| Reference key | English text |
| --- | --- |
| `settings.shortcuts.title` | Shortcuts |
| `settings.shortcuts.description` | Named lists of actions that start from a hotkey or the Start menu |
| `settings.shortcuts.open` | Open shortcuts file |
| `settings.shortcuts.reload` | Reload |
| `settings.shortcuts.run` | Run |
| `settings.shortcuts.list` | Your shortcuts |
| `settings.shortcuts.untitled` | Untitled shortcut |
| `settings.shortcuts.steps_one` | {{count}} step |
| `settings.shortcuts.steps_other` | {{count}} steps |
| `settings.shortcuts.stepsOff_one` | {{count}} step · Off |
| `settings.shortcuts.stepsOff_other` | {{count}} steps · Off |
| `settings.shortcuts.fileError` | The shortcuts file has an error |
| `settings.shortcuts.hotkeyTaken` | This hotkey is taken by another app |
| `settings.shortcuts.emptyTitle` | No shortcuts yet |
| `settings.shortcuts.emptyDesc` | Shortcuts live in a JSON file that you edit in any text editor. Create an example to see how they work. |
| `settings.shortcuts.createExample` | Create an example |

## Settings → Shortcuts → Problems

| Reference key | English text |
| --- | --- |
| `settings.shortcuts.problems.newerVersion` | This file uses format version {{version}}, which is newer than this version of Kiri supports |
| `settings.shortcuts.problems.emptyId` | This shortcut has no id |
| `settings.shortcuts.problems.badId` | The id can only use letters, digits, hyphens and underscores |
| `settings.shortcuts.problems.duplicateId` | Another shortcut already uses this id |
| `settings.shortcuts.problems.emptyName` | This shortcut has no name |
| `settings.shortcuts.problems.duplicateHotkey` | Another shortcut already uses this hotkey |
| `settings.shortcuts.problems.noSteps` | This shortcut has no steps |
| `settings.shortcuts.problems.volumeOutOfRange` | A volume step needs a level between 0 and 100 |
| `settings.shortcuts.problems.delayTooLong` | A delay is longer than 10 minutes and is cut to 10 minutes |

## Settings → Shortcuts → Problems → Hotkey

| Reference key | English text |
| --- | --- |
| `settings.shortcuts.problems.hotkey.empty` | The hotkey is empty |
| `settings.shortcuts.problems.hotkey.emptyPart` | The hotkey has nothing between two + signs |
| `settings.shortcuts.problems.hotkey.modifierAfterKey` | In the hotkey, {{modifier}} has to come before the key |
| `settings.shortcuts.problems.hotkey.twoKeys` | The hotkey has more than one key; use modifiers plus one key |
| `settings.shortcuts.problems.hotkey.unknownKey` | The hotkey uses a key Kiri doesn't know: {{key}} |
| `settings.shortcuts.problems.hotkey.noKey` | The hotkey has modifiers but no key |
| `settings.shortcuts.problems.hotkey.noModifier` | The hotkey needs Ctrl, Alt or Win |

## Settings → About

| Reference key | English text |
| --- | --- |
| `settings.about.version` | Version {{version}} |
| `settings.about.madeWith` | Made with |
| `settings.about.by` | by |
| `settings.about.authorTitle` | Unai Medina on GitHub |
| `settings.about.checking` | Checking… |
| `settings.about.available` | Update available (v{{version}}) |
| `settings.about.upToDate` | Kiri is up to date |
| `settings.about.downloading` | Downloading update… |
| `settings.about.installing` | Installing… |
| `settings.about.noUpdates` | No updates found |
| `settings.about.updateFailed` | Update failed. Try again. |
| `settings.about.check` | Check for updates |
| `settings.about.installDesc` | Install and restart |
| `settings.about.currentVersion` | Running v{{version}} |
| `settings.about.autoUpdate` | Automatic updates |
| `settings.about.autoUpdateDesc` | Install updates when Kiri starts |
| `settings.about.releaseNotes` | Release notes |
| `settings.about.export` | Export settings |
| `settings.about.exporting` | Exporting… |
| `settings.about.exported` | Exported |
| `settings.about.exportDesc` | Save settings to a file |
| `settings.about.import` | Import settings |
| `settings.about.importing` | Importing… |
| `settings.about.imported` | Imported |
| `settings.about.importDesc` | Load settings from a file |
| `settings.about.madeBy` | Made by |
| `settings.about.license` | GPL-3.0 license |
| `settings.about.licenseTitle` | Read the license on GitHub |

## Settings → Dialogs

| Reference key | English text |
| --- | --- |
| `settings.dialogs.resetTitle` | Reset Kiri to defaults |
| `settings.dialogs.resetBody` | All settings return to their defaults and Kiri restarts. Pinned apps and custom icons are kept. |
| `settings.dialogs.resetConfirm` | Reset and restart |
| `settings.dialogs.exportTitle` | Export Kiri settings |
| `settings.dialogs.importTitle` | Import Kiri settings |

## Dock → Tray

| Reference key | English text |
| --- | --- |
| `dock.tray.title` | Show hidden icons |
| `dock.tray.empty` | No hidden tray icons |
| `dock.tray.iconLabel` | {{name}}, tray icon {{index}} |

## Dock → Menu

| Reference key | English text |
| --- | --- |
| `dock.menu.openNewInstance` | Open new instance |
| `dock.menu.pin` | Pin to dock |
| `dock.menu.unpin` | Unpin from dock |
| `dock.menu.changeIcon` | Change icon… |
| `dock.menu.resetIcon` | Reset icon |
| `dock.menu.hideInBackground` | Hide from dock when in background |
| `dock.menu.showInBackground` | Show in dock when in background |
| `dock.menu.addApp` | Add app to dock… |
| `dock.menu.appOptions` | Kiri options |
| `dock.menu.quitApp` | Quit {{name}} |
| `dock.menu.closeWindow` | Close window |
| `dock.menu.closeAllWindows` | Close all windows |
| `dock.menu.back` | Back |

## Dock → Options

| Reference key | English text |
| --- | --- |
| `dock.options.openSettings` | Open settings |
| `dock.options.restart` | Restart Kiri |
| `dock.options.clearIconCache` | Clear icon cache |
| `dock.options.showHiddenBackground` | Show hidden background apps |
| `dock.options.quit` | Quit Kiri |

## Dock → Add App

| Reference key | English text |
| --- | --- |
| `dock.addApp.searchPlaceholder` | Search apps |
| `dock.addApp.noResults` | No results |
| `dock.addApp.emptyHint` | Running apps show up here — search to pin anything else |
| `dock.addApp.running` | Running |
| `dock.addApp.allApps` | All apps |

## Dock → Tooltip

| Reference key | English text |
| --- | --- |
| `dock.tooltip.start` | Start |
| `dock.tooltip.closeWindow` | Close window |

## Dock → Settings previews

| Reference key | English text |
| --- | --- |
| `dock.preview.imageAlt` | Preview {{index}} |

## Dock → Toast

| Reference key | English text |
| --- | --- |
| `dock.toast.setIconFailed` | Failed to set icon |
| `dock.toast.actionFailed` | Could not complete this action. |

## Dock → Icon Picker

| Reference key | English text |
| --- | --- |
| `dock.iconPicker.images` | Images |

## Start Menu

| Reference key | English text |
| --- | --- |
| `startMenu.searchPlaceholder` | Search apps |
| `startMenu.pinned` | Pinned |
| `startMenu.allApps` | All apps |
| `startMenu.pinnedEmpty` | Nothing pinned yet. Right-click an app in All apps to pin it here. |
| `startMenu.loading` | Loading apps… |
| `startMenu.noApps` | No apps found |
| `startMenu.noResults` | No apps match “{{query}}” |
| `startMenu.pin` | Pin to Start |
| `startMenu.unpin` | Unpin from Start |
| `startMenu.moveLeft` | Move left |
| `startMenu.moveRight` | Move right |
| `startMenu.moveToFolder` | Move to “{{name}}” |
| `startMenu.removeFromFolder` | Remove from folder |
| `startMenu.runAsAdmin` | Run as administrator |
| `startMenu.pinToDock` | Pin to dock |
| `startMenu.unpinFromDock` | Unpin from dock |
| `startMenu.openFileLocation` | Open file location |
| `startMenu.uninstall` | Uninstall |
| `startMenu.renameFolder` | Rename folder |
| `startMenu.ungroupFolder` | Ungroup folder |
| `startMenu.folderName` | Folder name |
| `startMenu.defaultFolderName` | Folder |
| `startMenu.backToPinned` | Back to Pinned |
| `startMenu.shortcut` | Shortcut |
| `startMenu.power` | Power |
| `startMenu.lock` | Lock |
| `startMenu.sleep` | Sleep |
| `startMenu.signOut` | Sign out |
| `startMenu.restart` | Restart |
| `startMenu.shutdown` | Shut down |

## Start Menu → Filter

| Reference key | English text |
| --- | --- |
| `startMenu.filter.all` | All |
| `startMenu.filter.desktop` | Desktop |
| `startMenu.filter.store` | Store |

## Run Dialog

| Reference key | English text |
| --- | --- |
| `runDialog.title` | Run |
| `runDialog.placeholder` | Program, folder, file or address |
| `runDialog.run` | Run |
| `runDialog.runAsAdmin` | Run as administrator |
| `runDialog.keyCtrl` | Ctrl |
| `runDialog.keyShift` | Shift |
| `runDialog.keyEnter` | Enter |
| `runDialog.browse` | Browse… |
| `runDialog.notFound` | Windows can't find “{{name}}”. Make sure you typed the name correctly, and then try again. |
| `runDialog.filterPrograms` | Programs |
| `runDialog.filterAll` | All files |

## Shortcuts

| Reference key | English text |
| --- | --- |
| `shortcuts.failed` | {{name}} didn't finish |
| `shortcuts.crashed` | Something went wrong while it ran |

## Notch → Status

| Reference key | English text |
| --- | --- |
| `notch.status.weatherTooltip` | {{condition}} — {{city}} |
| `notch.status.cpuUsage` | CPU usage |
| `notch.status.ramUsage` | RAM usage |
| `notch.status.freeDiskSpace` | Free disk space |
| `notch.status.networkSpeed` | Network speed |
| `notch.status.updateAvailable` | Update available |
| `notch.status.lowBattery` | Low battery |
| `notch.status.charging` | Charging |
| `notch.status.onBattery` | On battery |

## Notch → Music controls

| Reference key | English text |
| --- | --- |
| `notch.music.artAlt` | Art |
| `notch.music.volume` | Volume |
| `notch.music.audioOutput` | Audio output |

## Notch → Calendar and timer

| Reference key | English text |
| --- | --- |
| `notch.calendar.start` | Start |
| `notch.calendar.pause` | Pause |
| `notch.calendar.resume` | Resume |
| `notch.calendar.restart` | Restart |
| `notch.calendar.reset` | Reset |
| `notch.calendar.setDuration` | Set duration |
| `notch.calendar.timesUp` | Time's up |
| `notch.calendar.clickToEdit` | Click to edit |
| `notch.calendar.endsAt` | ends {{time}} |
| `notch.calendar.pausedEndsAt` | Paused · ends {{time}} |
| `notch.calendar.clickToSetDuration` | Click to set a duration |
| `notch.calendar.timerDurationAria` | Set timer duration |
| `notch.calendar.presetMinutes` | {{count}}m |

## Notch → Command Center

| Reference key | English text |
| --- | --- |
| `notch.commandCenter.toggleHint` | Click to toggle, right-click for settings |
| `notch.commandCenter.wifi` | Wi-Fi |
| `notch.commandCenter.on` | On |
| `notch.commandCenter.off` | Off |
| `notch.commandCenter.connected` | Connected |
| `notch.commandCenter.notConnected` | Not connected |
| `notch.commandCenter.dockMode` | Dock mode |
| `notch.commandCenter.cycleDockMode` | Cycle dock mode: {{fixed}} / {{smart}} / {{peek}} |
| `notch.commandCenter.bluetooth` | Bluetooth |
| `notch.commandCenter.notchMode` | Notch mode |
| `notch.commandCenter.cycleNotchMode` | Cycle notch mode: {{fixed}} / {{smart}} / {{peek}} |
| `notch.commandCenter.focusDnd` | Focus / DND: {{state}} |
| `notch.commandCenter.energySaver` | Energy saver: {{state}} — click to open Settings |
| `notch.commandCenter.systemTray` | System tray |
| `notch.commandCenter.notificationCenter` | Notification center |
| `notch.commandCenter.appSettings` | Kiri settings |
| `notch.commandCenter.restartApp` | Restart Kiri |
| `notch.commandCenter.volume` | Volume |
| `notch.commandCenter.brightness` | Brightness |
| `notch.commandCenter.ethernet` | Ethernet |
| `notch.commandCenter.ethernetAndWifi` | Ethernet + Wi-Fi |
| `notch.commandCenter.openEthernetSettings` | Open Ethernet settings |

## Notch → System

| Reference key | English text |
| --- | --- |
| `notch.system.title` | System |
| `notch.system.processor` | Processor |
| `notch.system.memory` | Memory |
| `notch.system.storage` | Storage |
| `notch.system.network` | Network |
| `notch.system.graphics` | Graphics |
| `notch.system.coreCount_one` | {{count}} core |
| `notch.system.coreCount_other` | {{count}} cores |
| `notch.system.ofTotal` | of {{total}} |
| `notch.system.freeOfTotal` | free of {{total}} |
| `notch.system.download` | ↓ {{value}} |
| `notch.system.upload` | ↑ {{value}} |
| `notch.system.quiet` | Quiet |
| `notch.system.active` | Active |
| `notch.system.busy` | Busy |

## Notch → Background Apps

| Reference key | English text |
| --- | --- |
| `notch.backgroundApps.title` | Background apps |
| `notch.backgroundApps.empty` | No apps are running in the background |
| `notch.backgroundApps.loading` | Loading… |

## Notch → Update Card

| Reference key | English text |
| --- | --- |
| `notch.updateCard.available` | Kiri {{version}} is available |
| `notch.updateCard.whatsNew` | What's new in Kiri {{version}} |
| `notch.updateCard.installing` | Installing Kiri {{version}}… |
| `notch.updateCard.failed` | Couldn't install Kiri {{version}} |
| `notch.updateCard.install` | Install and restart |
| `notch.updateCard.retry` | Try again |
| `notch.updateCard.later` | Later |
| `notch.updateCard.gotIt` | Got it |
| `notch.updateCard.viewOnGitHub` | View on GitHub |
| `notch.updateCard.preparing` | Preparing download… |
| `notch.updateCard.downloading` | Downloading… {{percent}}% |
| `notch.updateCard.restarting` | Restarting… |
| `notch.updateCard.noNotes` | This release has no notes. |

## Weather → Conditions

| Reference key | English text |
| --- | --- |
| `weather.conditions.clear` | Clear |
| `weather.conditions.mostlyClear` | Mostly clear |
| `weather.conditions.partlyCloudy` | Partly cloudy |
| `weather.conditions.overcast` | Overcast |
| `weather.conditions.fog` | Foggy |
| `weather.conditions.drizzle` | Drizzle |
| `weather.conditions.freezingDrizzle` | Freezing drizzle |
| `weather.conditions.rain` | Rainy |
| `weather.conditions.freezingRain` | Freezing rain |
| `weather.conditions.snow` | Snowy |
| `weather.conditions.showers` | Rain showers |
| `weather.conditions.snowShowers` | Snow showers |
| `weather.conditions.thunderstorm` | Stormy |
| `weather.conditions.unknown` | Unknown |

## Overlays → Volume

| Reference key | English text |
| --- | --- |
| `overlay.volume.mute` | Mute |
| `overlay.volume.unmute` | Unmute |
| `overlay.volume.mixer` | App volume mixer |
| `overlay.volume.loading` | Loading… |
| `overlay.volume.sessionsError` | Couldn't read audio sessions |
| `overlay.volume.noApps` | No apps with audio |

## Overlays → Update

| Reference key | English text |
| --- | --- |
| `overlay.update.checking` | Checking for updates… |
| `overlay.update.downloading` | Downloading update… {{percent}}% |
| `overlay.update.installing` | Installing update… |

## Notch and system controls

| Reference key | English text |
| --- | --- |
| `ui.app.f` | F |
| `ui.app.c` | C |
| `ui.app.previousPanel` | Previous panel |
| `ui.app.nextPanel` | Next panel |
| `ui.app.openMusic` | Open music |
| `ui.app.leftClickToToggleRightClickForNetworks` | Click to toggle, right-click for networks |
| `ui.app.wiFiNetworks` | Wi-Fi networks |
| `ui.app.leftClickToToggleRightClickForDevices` | Click to toggle, right-click for devices |
| `ui.app.connectedCount_one` | {{count}} connected |
| `ui.app.connectedCount_other` | {{count}} connected |
| `ui.app.bluetoothDevices` | Bluetooth devices |
| `ui.app.doNotDisturbOpenWindowsNotificationSettings` | Do not disturb — open Windows notification settings |
| `ui.app.muteVolume` | Mute volume |
| `ui.app.restoreVolume` | Restore volume |
| `ui.app.minimizeBrightness` | Minimize brightness |
| `ui.app.restoreBrightness` | Restore brightness |
| `ui.app.typeToSetDuration` | Type to set duration |
| `ui.app.setTimerDurationAsMinutesAndSecondsForExample1230` | Set timer duration as minutes and seconds, for example 1230 for 12 minutes 30 seconds |
| `ui.app.dropFilesOrSelectedTextHere` | Drop files or selected text here |
| `ui.app.textValue1Chars` | Text · {{value1}} chars |
| `ui.app.removeFromShelf` | Remove from shelf |
| `ui.app.openShelfCount_one` | Open shelf: {{count}} item |
| `ui.app.openShelfCount_other` | Open shelf: {{count}} items |
| `ui.app.openMusicValue1` | Open music: {{value1}} |
| `ui.app.inserted` | Inserted |
| `ui.app.removed` | Removed |
| `ui.app.unplugged` | Unplugged |
| `ui.app.disconnected` | Disconnected |
| `ui.app.case` | Case |
| `ui.app.shelfIsFullShelfMaxItemsRemoveAnItemFirst` | Shelf is full ({{SHELF\_MAX\_ITEMS}}) — remove an item first |
| `ui.app.shelfIsFullAddedRoomOfValue2Items` | Shelf is full — added {{room}} of {{value2}} items |
| `ui.app.copiedToClipboard` | Copied to clipboard |
| `ui.app.fileNoLongerExistsRemovedFromShelf` | File no longer exists — removed from shelf |
| `ui.app.couldnTOpenTheFile` | Couldn't open the file |

## Bluetooth panel

| Reference key | English text |
| --- | --- |
| `ui.bluetoothPanel.typePinOnTheDevice` | Type {{pin}} on the device, then press Enter on it. |
| `ui.bluetoothPanel.doesTheDeviceShowPin` | Does the device show {{pin}}? |
| `ui.bluetoothPanel.yesPair` | Yes, pair |
| `ui.bluetoothPanel.no` | No |
| `ui.bluetoothPanel.pinShownOnTheDevice` | PIN shown on the device |
| `ui.bluetoothPanel.pair` | Pair |
| `ui.bluetoothPanel.lookingForDevicesMakeSureYoursIsInPairingMode` | Looking for devices. Make sure yours is in pairing mode. |
| `ui.bluetoothPanel.pairing` | Pairing… |
| `ui.bluetoothPanel.clickToPair` | Click to pair |
| `ui.bluetoothPanel.looksLike` | Looks like |
| `ui.bluetoothPanel.noPairedDevices` | No paired devices |
| `ui.bluetoothPanel.addDevice` | Add device |
| `ui.bluetoothPanel.connectsOnItsOwnWhenItSTurnedOnAnd` | Connects on its own when it's turned on and in range. |
| `ui.bluetoothPanel.disconnect` | Disconnect |
| `ui.bluetoothPanel.connect` | Connect |
| `ui.bluetoothPanel.backToDevices` | Back to devices |
| `ui.bluetoothPanel.backToControls` | Back to controls |
| `ui.bluetoothPanel.addADevice` | Add a device |
| `ui.bluetoothPanel.bluetoothIsOff` | Bluetooth is off |
| `ui.bluetoothPanel.moreBluetoothSettings` | More Bluetooth settings |
| `ui.bluetoothPanel.refreshAndTryAgain` | Refresh and try again |
| `ui.bluetoothPanel.canConnectHeadphonesAndSpeakersOnly` | Kiri can connect headphones and speakers only |
| `ui.bluetoothPanel.theDeviceDidnTAnswerInTime` | The device didn't answer in time |
| `ui.bluetoothPanel.pairingWasCancelled` | Pairing was cancelled |
| `ui.bluetoothPanel.couldnTPairWithThisDevice` | Couldn't pair with this device |
| `ui.bluetoothPanel.putTheDeviceInPairingModeFirst` | Put the device in pairing mode first |
| `ui.bluetoothPanel.disconnecting` | Disconnecting… |
| `ui.bluetoothPanel.connecting` | Connecting… |
| `ui.bluetoothPanel.connectedValue1` | Connected · {{value1}}% |

## Calendar and timer

| Reference key | English text |
| --- | --- |
| `ui.calendar.calendarPageUpAndPageDownChangeMonthHoldShift` | Calendar. Page Up and Page Down change month; hold Shift to change year. Home returns to today. |
| `ui.calendar.month` | Month |
| `ui.calendar.year` | Year |
| `ui.calendar.doneChoosingMonth` | Done choosing month |
| `ui.calendar.changeMonthOrYearScrollToBrowseShiftScrollChanges` | Change month or year. Scroll to browse; Shift + scroll changes year. |
| `ui.calendar.browseMonths` | Browse months |
| `ui.calendar.previousMonth` | Previous month |
| `ui.calendar.nextMonth` | Next month |
| `ui.calendar.today` | Today |

## Connected devices panel

| Reference key | English text |
| --- | --- |
| `ui.connectedDevicesPanel.noBatteryInfo` | No battery info |
| `ui.connectedDevicesPanel.connectedDevices` | Connected devices |
| `ui.connectedDevicesPanel.noDevicesConnected` | No devices connected |
| `ui.connectedDevicesPanel.minutesMin` | {{minutes}} min |
| `ui.connectedDevicesPanel.hoursHRestMin` | {{hours}} h {{rest}} min |
| `ui.connectedDevicesPanel.hoursH` | {{hours}} h |
| `ui.connectedDevicesPanel.chargingValue1ToFull` | Charging · {{value1}} to full |
| `ui.connectedDevicesPanel.value1Left` | {{value1}} left |
| `ui.connectedDevicesPanel.onBattery` | On battery |
| `ui.connectedDevicesPanel.headphoneJack` | Headphone jack |
| `ui.connectedDevicesPanel.usb` | USB |
| `ui.connectedDevicesPanel.eachBudAndTheCase` | Each bud and the case |

## Welcome and setup

| Reference key | English text |
| --- | --- |
| `ui.onboarding.staysVisibleWithYourClockAndQuickInformationInReach` | Stays visible, with your clock and quick information in reach. |
| `ui.onboarding.movesAsideWhenAWindowOverlapsItReturnToThe` | Moves aside when a window overlaps it.<br>Return to the top edge to reveal it. |
| `ui.onboarding.waitsAtTheTopEdgeMoveThereToRevealIt` | Waits at the top edge.<br>Move there to reveal it. |
| `ui.onboarding.staysVisibleAndReservesSpaceBeneathYourWindows` | Stays visible and reserves space beneath your windows. |
| `ui.onboarding.movesAsideWhenAWindowOverlapsItReturnToThe2` | Moves aside when a window overlaps it.<br>Return to the bottom edge to reveal it. |
| `ui.onboarding.waitsAtTheBottomEdgeMoveThereToRevealIt` | Waits at the bottom edge.<br>Move there to reveal it. |
| `ui.onboarding.theIsland` | The Island |
| `ui.onboarding.theDock` | The Dock |
| `ui.onboarding.default` | Default:  |
| `ui.onboarding.defaultMode` | Default: {{mode}} |
| `ui.onboarding.welcomeTitle` | Welcome to Kiri |
| `ui.onboarding.welcomeSummary` | A dock, a notch and quick controls for your Windows desktop. |
| `ui.onboarding.meetTheIsland` | Meet the Island |
| `ui.onboarding.musicWidgetsAndQuickControlsTogetherAtTheTopOf` | Music, widgets and quick controls, together at the top of your screen. |
| `ui.onboarding.keepItInReach` | Keep it in reach |
| `ui.onboarding.chooseWhenYourIslandStaysOnScreen` | Choose when your Island stays on screen. |
| `ui.onboarding.meetTheDock` | Meet the Dock |
| `ui.onboarding.yourAppsLiveDownHereNowInPlaceOfThe` | Your apps live down here now, in place of the Windows taskbar. |
| `ui.onboarding.giveYourAppsSomeSpace` | Give your apps some space |
| `ui.onboarding.chooseWhenYourDockStaysOnScreen` | Choose when your Dock stays on screen. |
| `ui.onboarding.aLittleLessInterruption` | A little less interruption |
| `ui.onboarding.volumeAndBrightnessOnScreenSides` | Kiri puts volume and brightness controls on the sides of your screen. |
| `ui.onboarding.makeYourselfAtHome` | Make yourself at home |
| `ui.onboarding.aFewSmallChoicesYourWay` | A few small choices, your way. |
| `ui.onboarding.alreadySetUp` | Already set up |
| `ui.onboarding.alreadyRunningTryIt` | Kiri is running. Try the notch and the dock. |
| `ui.onboarding.closeSetup` | Close setup |
| `ui.onboarding.dark` | Dark |
| `ui.onboarding.light` | Light |
| `ui.onboarding.customCurrent` | Custom (current) |
| `ui.onboarding.adaptiveColor` | Windows accent |
| `ui.onboarding.startWithWindows` | Start with Windows |
| `ui.onboarding.automaticUpdates` | Automatic updates |
| `ui.onboarding.gettingThingsReady` | Getting things ready… |
| `ui.onboarding.stepValue1OfValue2` | Step {{value1}} of {{value2}} |
| `ui.onboarding.previousStep` | Previous step |
| `ui.onboarding.skip` | Skip |
| `ui.onboarding.saving` | Saving… |
| `ui.onboarding.showMeAround` | Show me around |
| `ui.onboarding.getStarted` | Get started |
| `ui.onboarding.continue` | Continue |
| `ui.onboarding.hoverToRevealWidgets` | Hover to reveal widgets. |
| `ui.onboarding.whileHoveringClickSwipeOrScrollToOpenAndSwitch` | While hovering, click, swipe or scroll to open and switch modes. |
| `ui.onboarding.findQuickControlsAndSettingsInCommandCenter` | Find quick controls and Settings in Command Center. |
| `ui.onboarding.hoverForWindowPreviews` | Hover for window previews. |
| `ui.onboarding.dragYourAppsToReorderThem` | Drag your apps to reorder them. |
| `ui.onboarding.useYourKeyboardControlsAsUsual` | Use your keyboard controls as usual. |
| `ui.onboarding.enableEdgeHoverInSettings` | Enable edge hover in Settings. |
| `ui.onboarding.openSettingsFromCommandCenter` | Open Settings from Command Center. |
| `ui.onboarding.orRightClickTheDockForOptions` | Or right-click the dock for Kiri options. |
| `ui.onboarding.quitToRestoreTheWindowsTaskbar` | Quit Kiri to restore the Windows taskbar. |
| `ui.onboarding.couldnTLoadSetupValue1` | Couldn't load setup: {{value1}} |
| `ui.onboarding.couldnTFinishSetupPleaseTryAgainValue1` | Couldn't finish setup. Please try again. {{value1}} |
| `ui.onboarding.couldnTChangeAppearancePleaseTryAgainValue1` | Couldn't change appearance. Please try again. {{value1}} |
| `ui.onboarding.couldnTFinishSavingPleaseTryAgainValue1` | Couldn't finish saving. Please try again. {{value1}} |

## Wi-Fi panel

| Reference key | English text |
| --- | --- |
| `ui.wifiPanel.thisNetworkNeedsASignInWindowsHandles` | This network needs a sign-in Windows handles. |
| `ui.wifiPanel.password` | Password |
| `ui.wifiPanel.forget` | Forget |
| `ui.wifiPanel.wiFiIsOff` | Wi-Fi is off |
| `ui.wifiPanel.windowsOnlyListsWiFiNetworksForAppsWithLocation` | Windows only lists Wi-Fi networks for apps with location access. |
| `ui.wifiPanel.locationSettings` | Location settings |
| `ui.wifiPanel.lookingForNetworks` | Looking for networks… |
| `ui.wifiPanel.noNetworksFound` | No networks found |
| `ui.wifiPanel.scanForNetworks` | Scan for networks |
| `ui.wifiPanel.moreWiFiSettings` | More Wi-Fi settings |
| `ui.wifiPanel.wrongPassword` | Wrong password |
| `ui.wifiPanel.enterThePassword` | Enter the password |
| `ui.wifiPanel.wiFiPasswordsAre8To63Characters` | Wi-Fi passwords are 8 to 63 characters |
| `ui.wifiPanel.connectToThisNetworkInWindowsSettings` | Connect to this network in Windows Settings |
| `ui.wifiPanel.thisNetworkIsOutOfRange` | This network is out of range |
| `ui.wifiPanel.couldnTConnectInTime` | Couldn't connect in time |
| `ui.wifiPanel.noWiFiAdapterFound` | No Wi-Fi adapter found |
| `ui.wifiPanel.locationAccessIsOff` | Location access is off |
| `ui.wifiPanel.saved` | Saved |
| `ui.wifiPanel.secured` | Secured |

## Tray Panel

| Reference key | English text |
| --- | --- |
| `ui.trayPanel.refresh` | Refresh tray icons |
| `ui.trayPanel.empty` | No apps are in the system tray |
| `ui.trayPanel.iconHint` | {{name}} — Click to open, right-click for its menu |
| `ui.trayPanel.actionFailed` | Windows couldn't open this tray icon. Try again. |

## Device groups

| Reference key | English text |
| --- | --- |
| `ui.connectedDevices.needsCharging` | Needs charging |
| `ui.connectedDevices.thisPc` | This PC |
| `ui.connectedDevices.audio` | Audio |
| `ui.connectedDevices.phoneWatch` | Phone &amp; watch |
| `ui.connectedDevices.accessories` | Accessories |
| `ui.connectedDevices.drivesCameras` | Drives &amp; cameras |
| `ui.connectedDevices.other` | Other |
| `ui.connectedDevices.leftBud` | L |
| `ui.connectedDevices.rightBud` | R |

## Device appearance

| Reference key | English text |
| --- | --- |
| `ui.deviceLooks.headphones` | Headphones |
| `ui.deviceLooks.earbuds` | Earbuds |
| `ui.deviceLooks.stemBuds` | Stem buds |
| `ui.deviceLooks.neckband` | Neckband |
| `ui.deviceLooks.speaker` | Speaker |
| `ui.deviceLooks.earbudsUsbC` | Earbuds (USB-C) |
| `ui.deviceLooks.earbuds35Mm` | Earbuds (3.5 mm) |
| `ui.deviceLooks.microphone` | Microphone |

## Dock

| Reference key | English text |
| --- | --- |
| `ui.dock.runningInBackground` | Running in background |
| `ui.dock.countOpenWindows_one` | {{count}} open window |
| `ui.dock.countOpenWindows_other` | {{count}} open windows |
| `ui.dock.taskView` | Task view |
| `ui.dock.open` | Open |
| `ui.dock.eject` | Eject |
| `ui.dock.removeFromDock` | Remove from Dock |
| `ui.dock.openTaskView` | Open task view |
| `ui.dock.hideTaskView` | Hide task view |
| `ui.dock.trayMenuValue1` | Tray menu {{value1}} |
| `ui.dock.appTrayMenu` | App tray menu |
| `ui.dock.close` | Close |
| `ui.dock.allWindows` | all windows |
| `ui.dock.window` | window |
| `ui.dock.installedApps` | Installed Apps |
| `ui.dock.powerOptions` | Power Options |
| `ui.dock.deviceManager` | Device Manager |
| `ui.dock.networkConnections` | Network Connections |
| `ui.dock.diskManagement` | Disk Management |
| `ui.dock.computerManagement` | Computer Management |
| `ui.dock.taskManager` | Task Manager |
| `ui.dock.taskbarSettings` | Taskbar Settings |

## Dock folders

| Reference key | English text |
| --- | --- |
| `ui.dockExtras.desktop` | Desktop |
| `ui.dockExtras.downloads` | Downloads |
| `ui.dockExtras.documents` | Documents |
| `ui.dockExtras.pictures` | Pictures |
| `ui.dockExtras.music` | Music |
| `ui.dockExtras.videos` | Videos |

## Settings: About

| Reference key | English text |
| --- | --- |
| `ui.aboutTab.appLogo` | Kiri logo |
| `ui.aboutTab.author` | Unai Medina |
| `ui.aboutTab.exportFailedTryAgain` | Export failed. Try again. |
| `ui.aboutTab.importFailedCheckTheFileAndTryAgain` | Import failed. Check the file and try again. |

## Settings: Appearance

| Reference key | English text |
| --- | --- |
| `ui.appearanceTab.edgeShine` | Edge shine |
| `ui.appearanceTab.softReflectionsAroundTheDockAndNotchTurnOffIf` | Soft reflections around the dock and notch. Turn off if animations feel less smooth. |

## Settings: Dock

| Reference key | English text |
| --- | --- |
| `ui.dockTab.revealInstantlyOnBottomEdgeContact` | Reveal instantly on bottom edge contact |
| `ui.dockTab.restOnTheBottomEdgeForDockedgedelayMsToReveal` | Rest on the bottom edge for {{dockEdgeDelay}}ms to reveal |
| `ui.dockTab.showBackgroundApps` | Background apps |
| `ui.dockTab.keepAppsInTheDockWhenTheyCloseToThe` | Keep apps in the dock when they close to the system tray |
| `ui.dockTab.appSeparator` | App separator |
| `ui.dockTab.showADividerBeforeUnpinnedApps` | Show a divider before unpinned apps |
| `ui.dockTab.showTheTaskViewButtonBesideStart` | Show the Task view button beside Start |
| `ui.dockTab.dockExtras` | Dock extras |
| `ui.dockTab.showDrivesFoldersAndTheRecycleBinBesideTheApps` | Show drives, folders and the Recycle Bin beside the apps |
| `ui.dockTab.manageDockExtras` | Manage dock extras |
| `ui.dockTab.drivesFoldersAndRecycleBin` | Drives, folders and Recycle Bin |
| `ui.dockTab.drives` | Drives |
| `ui.dockTab.fixedRemovableAndConnectedNetworkDrives` | Fixed, removable and connected network drives |
| `ui.dockTab.recycleBin` | Recycle Bin |
| `ui.dockTab.showTheRecycleBinInTheExtras` | Show the Recycle Bin in the extras |
| `ui.dockTab.specialFolders` | Special folders |
| `ui.dockTab.pickTheFoldersThatAppearInTheExtras` | Pick the folders that appear in the extras |
| `ui.dockTab.customFolders` | Custom folders |
| `ui.dockTab.addAnyFolderToTheExtrasSection` | Add any folder to the extras section |
| `ui.dockTab.removeFolder` | Remove folder |
| `ui.dockTab.addFolder` | Add folder… |
| `ui.dockTab.driveNotConnected` | {{letter}}: (not connected) |

## Settings previews

| Reference key | English text |
| --- | --- |
| `ui.featurePreview.clock` | Clock |
| `ui.featurePreview.timeFormatAndUpdateStatusAsTheyAppearInThe` | Time format and update status as they appear in the notch. |
| `ui.featurePreview.batteryAlert` | Battery alert |
| `ui.featurePreview.theAlertThresholdControlsWhenTheLowBatteryPulseAppears` | The alert threshold controls when the low-battery pulse appears. |
| `ui.featurePreview.yourThemeOnTheNotchAndDock` | Your theme on the notch and dock. |
| `ui.featurePreview.resting` | Resting |
| `ui.featurePreview.theSameCompactNotchShownOnYourDesktop` | The same compact notch shown on your desktop. |
| `ui.featurePreview.deviceAlert` | Device alert |
| `ui.featurePreview.usbAlertWakesTheNotch` | A USB alert wakes the notch, even when it is hidden. |
| `ui.featurePreview.musicControlsAppearWhenAPlayerIsActive` | Music controls appear when a player is active. |
| `ui.featurePreview.theDockRisesFromTheBottomEdge` | The dock rises from the bottom edge. |
| `ui.featurePreview.volumeHudSlidesInFromTheLeftEdge` | The volume overlay slides in from the left edge. |
| `ui.featurePreview.theBrightnessHudAppearsOnTheRightEdge` | The brightness overlay appears on the right edge. |
| `ui.featurePreview.1mb` | 1MB |
| `ui.featurePreview.musicModeIsOff` | Music mode is off |
| `ui.featurePreview.flashDrive` | Flash drive |
| `ui.featurePreview.pluggedIn` | Plugged in |
| `ui.featurePreview.sampleAudioVisualizer` | Sample audio visualizer |
| `ui.featurePreview.updateIndicator` | Update indicator |
| `ui.featurePreview.collapseNotch` | Collapse notch |
| `ui.featurePreview.openPlayer` | Open player |
| `ui.featurePreview.sampleVolumeMixer` | Sample volume mixer |
| `ui.featurePreview.sampleAppVolume` | Sample app volume |
| `ui.featurePreview.unmuteSampleApp` | Unmute sample app |
| `ui.featurePreview.muteSampleApp` | Mute sample app |
| `ui.featurePreview.24HourTime` | 24-hour time |
| `ui.featurePreview.12HourTime` | 12-hour time |
| `ui.featurePreview.alwaysVisible` | Always visible |
| `ui.featurePreview.dockOff` | Dock off |
| `ui.featurePreview.featurePreview` | Feature preview |
| `ui.featurePreview.preview` | Preview |
| `ui.featurePreview.replayPreview` | Replay preview |
| `ui.featurePreview.hidePreview` | Hide preview |
| `ui.featurePreview.showPreview` | Show preview |
| `ui.featurePreview.tabPreviews` | {{tab}} previews |

## Settings: General

| Reference key | English text |
| --- | --- |
| `ui.generalTab.setupGuide` | Setup guide |
| `ui.generalTab.replaySetupAndTheQuickGuide` | Replay setup and the quick guide |
| `ui.generalTab.openSetup` | Open setup |
| `ui.generalTab.saveBeforeSetup` | Save your settings successfully before opening setup. |

## Settings: Notch

| Reference key | English text |
| --- | --- |
| `ui.notchTab.atLeastOnePanel` | The notch needs at least one panel |
| `ui.notchTab.restOnTheTopEdgeForNotchedgedelayMsToReveal` | Rest on the top edge for {{notchEdgeDelay}}ms to reveal |
| `ui.notchTab.panels` | Panels |
| `ui.notchTab.mondayFirstCalendar` | Week starts on Monday |
| `ui.notchTab.startEachWeekOnMondayInsteadOfSunday` | Start each week on Monday instead of Sunday |
| `ui.notchTab.commandCenter` | Command Center |
| `ui.notchTab.quickTogglesWiFiAndBluetooth` | Quick toggles, Wi-Fi and Bluetooth |
| `ui.notchTab.system` | System |
| `ui.notchTab.systemPanelDesc` | Live CPU, memory, storage, network and graphics. System widgets open it. |
| `ui.notchTab.connectedDevices` | Connected devices |
| `ui.notchTab.batteriesAndAudioOfYourConnectedDevices` | Batteries and audio of your connected devices |
| `ui.notchTab.rememberLastPanel` | Remember last panel |
| `ui.notchTab.reopenThePanelYouLastUsedTurnOffToChoose` | Reopen the panel you last used; turn off to choose a fixed default |
| `ui.notchTab.defaultPanel` | Default panel |
| `ui.notchTab.openThisPanelWhenYouClickTheNotch` | Open this panel when you click the notch |
| `ui.notchTab.musicOptions` | Music options |
| `ui.notchTab.layoutAndVisualEffects` | Layout and visual effects |
| `ui.notchTab.shelf` | Shelf |
| `ui.notchTab.keepItems` | Keep items |
| `ui.notchTab.keepShelfItemsAfterAppCloses` | Keep shelf items after Kiri closes |
| `ui.notchTab.chooseStatusWidgets` | Status widgets |
| `ui.notchTab.arrangeWhatAppearsBesideTheClock` | Arrange what appears beside the clock |

## Dock preview

| Reference key | English text |
| --- | --- |
| `ui.previewDock.dockIsOff` | Dock is off |
| `ui.previewDock.previewName` | Preview {{name}} |
| `ui.previewDock.folders` | Folders |
| `ui.previewDock.customFolder` | Custom folder |

## Music preview

| Reference key | English text |
| --- | --- |
| `ui.previewMediaPlayer.sampleTrack` | Sample track |
| `ui.previewMediaPlayer.appPreview` | Kiri preview |
| `ui.previewMediaPlayer.nextTrack` | Next track |
| `ui.previewMediaPlayer.anotherTrack` | Another track |
| `ui.previewMediaPlayer.previousSampleTrack` | Previous sample track |
| `ui.previewMediaPlayer.pauseSampleTrack` | Pause sample track |
| `ui.previewMediaPlayer.playSampleTrack` | Play sample track |
| `ui.previewMediaPlayer.nextSampleTrack` | Next sample track |
| `ui.previewMediaPlayer.sampleVolume` | Sample volume |
| `ui.previewMediaPlayer.showClassicMediaLayout` | Show classic media layout |
| `ui.previewMediaPlayer.showClassicLayout` | Show classic layout |
| `ui.previewMediaPlayer.playing` | Playing |
| `ui.previewMediaPlayer.paused` | Paused |
| `ui.previewMediaPlayer.sampleTrackPosition` | Sample track position |
| `ui.previewMediaPlayer.showSampleVolume` | Show sample volume |
| `ui.previewMediaPlayer.sampleAudioOutput` | Sample audio output |
| `ui.previewMediaPlayer.speakersSampleOutput` | Speakers · Sample output |
| `ui.previewMediaPlayer.showCompactMediaLayout` | Show compact media layout |
| `ui.previewMediaPlayer.showCompactLayout` | Show compact layout |

## Use Settings

| Reference key | English text |
| --- | --- |
| `ui.useSettings.addAFolderToTheDock` | Add a folder to the dock |

## Settings

| Reference key | English text |
| --- | --- |
| `ui.settings.startupLanguageAndHardware` | Startup, language and hardware |
| `ui.settings.makeEverySurfaceFeelAtHomeOnYourDesktop` | Theme, transparency and scale |
| `ui.settings.chooseWhatAppearsAtTheTopOfYourScreen` | What the notch shows at the top of the screen |
| `ui.settings.shapeTheTaskbarReplacementAroundYourWorkflow` | The dock that replaces the Windows taskbar |
| `ui.settings.keepQuickControlsVisibleOnlyWhenYouNeedThem` | Volume and brightness on the screen edges |
| `ui.settings.connectedAgentsAndCalendars` | Agents and calendars connected to Kiri |
| `ui.settings.versionUpdatesAndYourSettingsData` | Version, updates and settings data |
| `ui.settings.makeItYours` | Make it yours |
| `ui.settings.changesCouldNotBeSavedYourSavedSettingsHaveBeen` | Changes could not be saved. Your saved settings have been restored. |
| `ui.settings.dismissSaveError` | Dismiss save error |

## Battery tooltip

| Reference key | English text |
| --- | --- |
| `ui.batteryTooltip.restMin` | {{rest}} min |
| `ui.batteryTooltip.hoursHr` | {{hours}} hr |
| `ui.batteryTooltip.hoursHrRestMin` | {{hours}} hr {{rest}} min |
| `ui.batteryTooltip.fullyChargedPercent` | Fully charged ({{percent}}%) |
| `ui.batteryTooltip.value1PercentRemaining` | {{value1}} ({{percent}}%) remaining |
| `ui.batteryTooltip.percentRemaining` | {{percent}}% remaining |
| `ui.batteryTooltip.aboutValue1UntilFull` | About {{value1}} until full |
| `ui.batteryTooltip.powerModeValue1` | Power mode: {{value1}} |
| `ui.batteryTooltip.energySaverIsOn` | Energy saver is on |
| `ui.batteryTooltip.batteryHealthValue1OfOriginalCapacity` | Battery health: {{value1}}% of original capacity |

## Settings previews

| Reference key | English text |
| --- | --- |
| `preview.on` | on |
| `preview.off` | off |
| `preview.remembered` | remembered |
| `preview.clock` | {{format}} · Launch at login {{autostart}} · Update available: dot {{indicator}} |
| `preview.battery` | Sample battery: 15% · Alert threshold: {{threshold}}% |
| `preview.theme` | {{theme}} theme · {{opacity}}% opacity · {{scale}}% scale · Screen corners {{corners}} |
| `preview.resting` | {{mode}} mode · {{visibility}} · Weather {{weather}} · Panel {{panel}} |
| `preview.edgeDelay` | Edge delay {{delay}}ms |
| `preview.music` | Music mode {{enabled}} · Compact {{compact}} · Saved layout: {{layout}} · Glow {{glow}} |
| `preview.dock` | {{mode}} · Icon only {{icons}} · Extras {{position}} · Previews {{previews}} |
| `preview.dockMode` | {{mode}} mode |
| `preview.volume` | Volume HUD {{enabled}} · Edge hover {{edge}} |
| `preview.brightness` | Brightness HUD {{enabled}} · Edge hover {{edge}} |
| `preview.volumeOff` | Volume HUD is off |
| `preview.brightnessOff` | Brightness HUD is off |
| `preview.sampleVolume` | Sample volume |
| `preview.sampleBrightness` | Sample brightness |

## Settings previews → Panels

| Reference key | English text |
| --- | --- |
| `preview.panels.calendar` | Calendar |
| `preview.panels.command-center` | Command Center |
| `preview.panels.system` | System |
| `preview.panels.devices` | Devices |

## Settings previews → Themes

| Reference key | English text |
| --- | --- |
| `preview.themes.dark` | dark |
| `preview.themes.light` | light |
| `preview.themes.custom` | custom |
| `preview.themes.adaptive` | adaptive |

## Battery status

| Reference key | English text |
| --- | --- |
| `battery.pluggedCharging` | {{percent}}% available (plugged in, charging) |
| `battery.pluggedNotCharging` | {{percent}}% available (plugged in, not charging) |
| `battery.chargingPercent` | {{level}}%, charging |
