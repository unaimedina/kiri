<!-- Made from src/i18n/locales/en.json with `bun run i18n:reference`. Changes made here by hand are lost. -->
# Kiri's English texts

These are all the texts Kiri shows, for anyone who wants to translate some of them. Pick an area you know, translate as much or as little as you like, and send it in as described in [Help translate Kiri](../TRANSLATING.md). One area, or just a few phrases, is already a useful contribution.

Translate the right-hand column, **English text**. The **Reference key** on the left only tells us which message you mean, so it stays as it is. Anything in double braces, such as `{{count}}`, is a placeholder that Kiri replaces with a real value: keep it exactly as written, wherever it falls in your sentence.

The headings follow the way the texts are stored, not always the way the screens look, and one message can turn up in several places. Keys that end in `_one` and `_other` belong together: they are the singular and the plural of the same message.

The page is made from [`en.json`](../src/i18n/locales/en.json) and may contain texts that are not in the latest release yet. CI makes sure it matches that file.

## Used in several places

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

## Used in several places → Behavior

| Reference key | English text |
| --- | --- |
| `common.behavior.fixed` | Fixed |
| `common.behavior.smart` | Smart |
| `common.behavior.peek` | Peek |

## Used in several places → Media Layout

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

## Settings → Sidebar

| Reference key | English text |
| --- | --- |
| `settings.nav.search` | Search settings |
| `settings.nav.clearSearch` | Clear search |
| `settings.nav.noResults` | No results |

## Settings → Sidebar → Groups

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
| `settings.general.languageSystem` | System default |
| `settings.general.launchAtLogin` | Start when I sign in |
| `settings.general.launchAtLoginDesc` | Open Kiri when you sign in to Windows |
| `settings.general.updateIndicator` | Update indicator |
| `settings.general.updateIndicatorDesc` | Show a dot in the notch when an update is available |
| `settings.general.time24h` | 24-hour time |
| `settings.general.time24hDesc` | Use a 24-hour clock |
| `settings.general.lowBattery` | Warn about low battery |
| `settings.general.lowBatteryDesc` | Alert at {{percent}}% |
| `settings.general.reset` | Restore default settings |
| `settings.general.resetDesc` | Restore every setting and restart Kiri |
| `settings.general.restart` | Restart Kiri |
| `settings.general.restartDesc` | Reload the notch, dock and overlays |
| `settings.general.quit` | Quit Kiri |
| `settings.general.quitDesc` | Close Kiri and restore the Windows taskbar |
| `settings.general.languageFallbackDesc` | Volunteers translate Kiri. Anything they haven't reached yet appears in English. |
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
| `settings.dock.previewsDesc` | Point at an app to see its open windows |
| `settings.dock.showHiddenIcons` | Hidden tray icons |
| `settings.dock.showHiddenIconsDesc` | A button that gathers background apps you haven't pinned |
| `settings.dock.iconOnly` | Icons only |
| `settings.dock.iconOnlyDesc` | No tile behind app icons |
| `settings.dock.iconSize` | Icon size |
| `settings.dock.iconSizeDesc` | App icons are {{size}} px; the dock grows with them |
| `settings.dock.winNumber` | Win+number shortcuts |
| `settings.dock.winNumberDesc` | Win + a number from 1 to 9 opens the pinned app in that place |
| `settings.dock.customStartMenu` | Kiri Start menu |
| `settings.dock.customStartMenuDesc` | Open Kiri's Start menu from the Start button and the Win key |
| `settings.dock.runDialog` | Kiri Run box |
| `settings.dock.runDialogDesc` | Open Kiri's Run box with Win+R instead of the Windows one |
| `settings.dock.adaptive` | Adaptive width |
| `settings.dock.adaptiveDesc` | Fill the whole edge while a window is maximized |
| `settings.dock.startIcon` | Start button icon |
| `settings.dock.startIconDesc` | The icon on the dock's Start button |
| `settings.dock.startIconCustom` | Custom icon |
| `settings.dock.startIconReset` | Use the original icon |
| `settings.dock.iconDefault` | Default |
| `settings.dock.iconWindows` | Windows |

## Settings → Notch

| Reference key | English text |
| --- | --- |
| `settings.notch.behavior` | Notch behavior |
| `settings.notch.behaviorDesc` | When the notch stays on screen |
| `settings.notch.peekDelay` | Peek delay |
| `settings.notch.peekInstant` | Reveal instantly on top edge contact |
| `settings.notch.calendar` | Calendar and timer |
| `settings.notch.calendarDesc` | A month view with a timer beside it |
| `settings.notch.timerSound` | Timer sound |
| `settings.notch.timerSoundDesc` | Hear a short sound when time runs out |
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
| `settings.overlays.volumeEdge` | Open from the screen edge |
| `settings.overlays.volumeEdgeDesc` | Hover the left edge to adjust volume |
| `settings.overlays.brightness` | Brightness overlay |
| `settings.overlays.brightnessDesc` | Show brightness changes on the right edge |
| `settings.overlays.brightnessEdge` | Open from the screen edge |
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
| `settings.about.authorTitle` | Unai Medina on GitHub |
| `settings.about.checking` | Checking… |
| `settings.about.available` | Version {{version}} is ready to install |
| `settings.about.upToDate` | You have the latest version |
| `settings.about.downloading` | Downloading update… |
| `settings.about.installing` | Installing… |
| `settings.about.updateFailed` | Update failed. Try again. |
| `settings.about.check` | Look for updates |
| `settings.about.installDesc` | Install and restart |
| `settings.about.currentVersion` | Running v{{version}} |
| `settings.about.autoUpdate` | Automatic updates |
| `settings.about.autoUpdateDesc` | Install updates when Kiri starts |
| `settings.about.releaseNotes` | Release notes |
| `settings.about.export` | Export settings |
| `settings.about.exporting` | Exporting… |
| `settings.about.exported` | Exported |
| `settings.about.exportDesc` | Keep a copy of your settings in a file |
| `settings.about.import` | Import settings |
| `settings.about.importing` | Importing… |
| `settings.about.imported` | Imported |
| `settings.about.importDesc` | Bring in settings from a copy you saved |
| `settings.about.madeBy` | Made by |
| `settings.about.license` | MIT license |
| `settings.about.licenseTitle` | Read the license on GitHub |

## Settings → Dialogs

| Reference key | English text |
| --- | --- |
| `settings.dialogs.resetTitle` | Restore the default settings? |
| `settings.dialogs.resetBody` | Kiri goes back to how it was when you installed it, then restarts. Your pinned apps and the icons you changed stay. |
| `settings.dialogs.resetConfirm` | Restore and restart |
| `settings.dialogs.exportTitle` | Save a copy of Kiri's settings |
| `settings.dialogs.importTitle` | Open a copy of Kiri's settings |

## Dock → Notification icons

| Reference key | English text |
| --- | --- |
| `dock.tray.title` | Background apps |
| `dock.tray.empty` | Nothing is hidden here |
| `dock.tray.iconLabel` | {{name}}, notification icon {{index}} |

## Dock → Menu

| Reference key | English text |
| --- | --- |
| `dock.menu.openNewInstance` | Open another window |
| `dock.menu.pin` | Keep in dock |
| `dock.menu.unpin` | Stop keeping in dock |
| `dock.menu.changeIcon` | Change icon… |
| `dock.menu.resetIcon` | Reset icon |
| `dock.menu.hideInBackground` | Hide while it has no windows |
| `dock.menu.showInBackground` | Show even without windows |
| `dock.menu.addApp` | Add app to dock… |
| `dock.menu.appOptions` | Kiri options |
| `dock.menu.closeWindow` | Close window |
| `dock.menu.closeAllWindows` | Close all windows |
| `dock.menu.back` | Back |

## Dock → Options

| Reference key | English text |
| --- | --- |
| `dock.options.openSettings` | Open settings |
| `dock.options.restart` | Restart Kiri |
| `dock.options.clearIconCache` | Reload all icons |
| `dock.options.showHiddenBackground` | Bring back hidden apps |
| `dock.options.quit` | Quit Kiri |

## Dock → Add App

| Reference key | English text |
| --- | --- |
| `dock.addApp.searchPlaceholder` | Search apps |
| `dock.addApp.noResults` | No results |
| `dock.addApp.emptyHint` | Apps you open are listed here. Search to find any other. |
| `dock.addApp.running` | Running |
| `dock.addApp.allApps` | All apps |

## Dock → Tooltip

| Reference key | English text |
| --- | --- |
| `dock.tooltip.start` | Start |
| `dock.tooltip.closeWindow` | Close window |

## Dock → Toast

| Reference key | English text |
| --- | --- |
| `dock.toast.setIconFailed` | That icon couldn't be used |
| `dock.toast.actionFailed` | That didn't work. |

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
| `startMenu.pinToDock` | Keep in dock |
| `startMenu.unpinFromDock` | Stop keeping in dock |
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

## Run box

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
| `notch.status.freeDiskSpace` | Space left on disk |
| `notch.status.networkSpeed` | Network speed |
| `notch.status.updateAvailable` | Update available |
| `notch.status.lowBattery` | Low battery |
| `notch.status.charging` | Charging |
| `notch.status.onBattery` | On battery |

## Notch → Music

| Reference key | English text |
| --- | --- |
| `notch.music.volume` | Volume |
| `notch.music.audioOutput` | Audio output |

## Notch → Calendar

| Reference key | English text |
| --- | --- |
| `notch.calendar.start` | Start |
| `notch.calendar.pause` | Pause |
| `notch.calendar.resume` | Resume |
| `notch.calendar.restart` | Restart |
| `notch.calendar.reset` | Reset |
| `notch.calendar.timesUp` | Time's up |
| `notch.calendar.clickToEdit` | Change the time |
| `notch.calendar.endsAt` | ends {{time}} |
| `notch.calendar.pausedEndsAt` | On hold · would end at {{time}} |
| `notch.calendar.clickToSetDuration` | Choose how long |
| `notch.calendar.presetMinutes` | {{count}}m |

## Notch → Command Center

| Reference key | English text |
| --- | --- |
| `notch.commandCenter.wifi` | Wi-Fi |
| `notch.commandCenter.on` | On |
| `notch.commandCenter.off` | Off |
| `notch.commandCenter.connected` | Connected |
| `notch.commandCenter.notConnected` | Not connected |
| `notch.commandCenter.dockMode` | Dock mode |
| `notch.commandCenter.cycleDockMode` | Next dock mode ({{fixed}}, {{smart}}, {{peek}}) |
| `notch.commandCenter.bluetooth` | Bluetooth |
| `notch.commandCenter.notchMode` | Notch mode |
| `notch.commandCenter.cycleNotchMode` | Next notch mode ({{fixed}}, {{smart}}, {{peek}}) |
| `notch.commandCenter.energySaver` | Energy saver is {{state}}. Change it in Windows Settings |
| `notch.commandCenter.notificationCenter` | Notification center |
| `notch.commandCenter.appSettings` | Kiri settings |
| `notch.commandCenter.restartApp` | Restart Kiri |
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

## Overlay → Volume

| Reference key | English text |
| --- | --- |
| `overlay.volume.mute` | Mute |
| `overlay.volume.unmute` | Unmute |
| `overlay.volume.mixer` | Volume of each app |
| `overlay.volume.loading` | Loading… |
| `overlay.volume.sessionsError` | The list of apps isn't available |
| `overlay.volume.noApps` | Nothing is using sound |

## Overlay → Update

| Reference key | English text |
| --- | --- |
| `overlay.update.checking` | Checking for updates… |
| `overlay.update.downloading` | Downloading update… {{percent}}% |
| `overlay.update.installing` | Installing update… |

## Notch: timer, shelf and notices

| Reference key | English text |
| --- | --- |
| `ui.app.f` | F |
| `ui.app.c` | C |
| `ui.app.openMusic` | Open music |
| `ui.app.leftClickToToggleRightClickForNetworks` | Click to toggle, right-click for networks |
| `ui.app.wiFiNetworks` | Wi-Fi networks |
| `ui.app.leftClickToToggleRightClickForDevices` | Click to toggle, right-click for devices |
| `ui.app.connectedCount_one` | {{count}} connected |
| `ui.app.connectedCount_other` | {{count}} connected |
| `ui.app.bluetoothDevices` | Bluetooth devices |
| `ui.app.doNotDisturbHint` | Do not disturb. Change it in Windows Settings |
| `ui.app.muteVolume` | Mute volume |
| `ui.app.restoreVolume` | Restore volume |
| `ui.app.minimizeBrightness` | Minimize brightness |
| `ui.app.restoreBrightness` | Restore brightness |
| `ui.app.timerTyping` | Enter minutes and seconds |
| `ui.app.shelfEmpty` | Drag files or text to this shelf |
| `ui.app.shelfTextLength` | Text, {{value1}} characters |
| `ui.app.inserted` | Inserted |
| `ui.app.removed` | Removed |
| `ui.app.unplugged` | Unplugged |
| `ui.app.disconnected` | Disconnected |
| `ui.app.case` | Case |
| `ui.app.shelfFull` | The shelf holds {{SHELF\_MAX\_ITEMS}} items. Take one out to make room. |
| `ui.app.shelfPartlyAdded` | Only {{room}} of the {{value2}} items fit on the shelf |
| `ui.app.shelfCopied` | Ready to paste |
| `ui.app.shelfFileMissing` | That file was moved or deleted, so it left the shelf |
| `ui.app.shelfOpenFailed` | Windows couldn't open that file |

## Bluetooth

| Reference key | English text |
| --- | --- |
| `ui.bluetoothPanel.typePinOnTheDevice` | Type {{pin}} on the device, then press Enter on it. |
| `ui.bluetoothPanel.doesTheDeviceShowPin` | Does the device show {{pin}}? |
| `ui.bluetoothPanel.yesPair` | Yes, pair |
| `ui.bluetoothPanel.no` | No |
| `ui.bluetoothPanel.pinLabel` | Code on the device's screen |
| `ui.bluetoothPanel.pair` | Pair |
| `ui.bluetoothPanel.searching` | Searching nearby. Set your device to pair so that it appears here. |
| `ui.bluetoothPanel.pairing` | Pairing… |
| `ui.bluetoothPanel.pairHint` | Select to pair |
| `ui.bluetoothPanel.looksLike` | Looks like |
| `ui.bluetoothPanel.noneSaved` | You haven't paired anything yet |
| `ui.bluetoothPanel.addDevice` | Add device |
| `ui.bluetoothPanel.connectsItself` | Turn it on nearby and it connects without help. |
| `ui.bluetoothPanel.disconnect` | Disconnect |
| `ui.bluetoothPanel.connect` | Connect |
| `ui.bluetoothPanel.backToList` | Return to your devices |
| `ui.bluetoothPanel.backToCommandCenter` | Return to Command Center |
| `ui.bluetoothPanel.pairNew` | Pair something new |
| `ui.bluetoothPanel.radioOff` | Bluetooth is turned off |
| `ui.bluetoothPanel.openWindowsSettings` | Bluetooth in Windows Settings |
| `ui.bluetoothPanel.errorStale` | The list has changed. Refresh it and repeat. |
| `ui.bluetoothPanel.errorAudioOnly` | From here you can only connect audio devices |
| `ui.bluetoothPanel.errorNoAnswer` | No answer from the device |
| `ui.bluetoothPanel.errorCancelled` | You stopped pairing |
| `ui.bluetoothPanel.errorPairing` | Pairing with this device failed |
| `ui.bluetoothPanel.errorNotReady` | The device isn't ready to pair. Check its instructions. |
| `ui.bluetoothPanel.disconnecting` | Disconnecting… |
| `ui.bluetoothPanel.connecting` | Connecting… |
| `ui.bluetoothPanel.connectedBattery` | Connected, battery at {{value1}}% |

## Calendar

| Reference key | English text |
| --- | --- |
| `ui.calendar.year` | Year |
| `ui.calendar.closeMonthPicker` | Go back to the days |
| `ui.calendar.openMonthPicker` | Pick a month. The wheel moves by months, or by years while you hold Shift. |
| `ui.calendar.previousMonth` | Previous month |
| `ui.calendar.nextMonth` | Next month |
| `ui.calendar.today` | Today |

## Connected devices

| Reference key | English text |
| --- | --- |
| `ui.connectedDevicesPanel.batteryUnknown` | Battery level unknown |
| `ui.connectedDevicesPanel.connectedDevices` | Connected devices |
| `ui.connectedDevicesPanel.empty` | Nothing connected right now |
| `ui.connectedDevicesPanel.minutesMin` | {{minutes}} min |
| `ui.connectedDevicesPanel.hoursHRestMin` | {{hours}} h {{rest}} min |
| `ui.connectedDevicesPanel.hoursH` | {{hours}} h |
| `ui.connectedDevicesPanel.chargingTimeLeft` | Charging, full in {{value1}} |
| `ui.connectedDevicesPanel.value1Left` | {{value1}} left |
| `ui.connectedDevicesPanel.onBattery` | On battery |
| `ui.connectedDevicesPanel.headphoneJack` | Headphone jack |
| `ui.connectedDevicesPanel.usb` | USB |
| `ui.connectedDevicesPanel.partsHint` | Left, right and case separately |

## Welcome tour

| Reference key | English text |
| --- | --- |
| `ui.onboarding.notchFixedDesc` | Always there, so the time is one glance away. |
| `ui.onboarding.notchSmartDesc` | Gives way to windows that need its place.<br>Push the pointer to the top to call it back. |
| `ui.onboarding.notchPeekDesc` | Stays out of sight.<br>Push the pointer to the top to call it. |
| `ui.onboarding.dockFixedDesc` | Always there. Maximized windows end above it. |
| `ui.onboarding.dockSmartDesc` | Gives way to windows that need its place.<br>Push the pointer to the bottom to call it back. |
| `ui.onboarding.dockPeekDesc` | Stays out of sight.<br>Push the pointer to the bottom to call it. |
| `ui.onboarding.theIsland` | The Island |
| `ui.onboarding.theDock` | The Dock |
| `ui.onboarding.defaultMode` | Default: {{mode}} |
| `ui.onboarding.welcomeTitle` | Hello, this is Kiri |
| `ui.onboarding.welcomeSummary` | A dock, a notch and quick controls for your Windows desktop. |
| `ui.onboarding.meetTheIsland` | Meet the Island |
| `ui.onboarding.islandSummary` | The time, your music and the switches you use most, in one small pill. |
| `ui.onboarding.keepItInReach` | Keep it in reach |
| `ui.onboarding.islandModeSummary` | Should the Island always show, or step back when you need the room? |
| `ui.onboarding.meetTheDock` | Meet the Dock |
| `ui.onboarding.dockSummary` | It does the work of the Windows taskbar while Kiri is open. |
| `ui.onboarding.giveYourAppsSomeSpace` | Give your apps some space |
| `ui.onboarding.dockModeSummary` | Should the Dock always show, or step back when you need the room? |
| `ui.onboarding.aLittleLessInterruption` | A little less interruption |
| `ui.onboarding.volumeAndBrightnessOnScreenSides` | Kiri puts volume and brightness controls on the sides of your screen. |
| `ui.onboarding.makeYourselfAtHome` | Make yourself at home |
| `ui.onboarding.preferencesSummary` | Three last things. You can change them later in Settings. |
| `ui.onboarding.alreadySetUp` | Already set up |
| `ui.onboarding.alreadyRunningTryIt` | Kiri is running. Try the notch and the dock. |
| `ui.onboarding.closeSetup` | Close setup |
| `ui.onboarding.dark` | Dark |
| `ui.onboarding.light` | Light |
| `ui.onboarding.customCurrent` | Custom (current) |
| `ui.onboarding.adaptiveColor` | Windows accent |
| `ui.onboarding.autostart` | Open Kiri when I sign in |
| `ui.onboarding.automaticUpdates` | Automatic updates |
| `ui.onboarding.loading` | Just a moment… |
| `ui.onboarding.stepValue1OfValue2` | Step {{value1}} of {{value2}} |
| `ui.onboarding.previousStep` | Previous step |
| `ui.onboarding.skip` | Skip |
| `ui.onboarding.saving` | Saving… |
| `ui.onboarding.begin` | Take the tour |
| `ui.onboarding.getStarted` | Get started |
| `ui.onboarding.continue` | Continue |
| `ui.onboarding.islandHintHover` | Point at it to see more. |
| `ui.onboarding.islandHintPanels` | Click to open a panel, and use the wheel to go through the others. |
| `ui.onboarding.islandHintCommandCenter` | Command Center has Wi-Fi, sound and the way into Settings. |
| `ui.onboarding.dockHintPreviews` | Point at an app to see its windows. |
| `ui.onboarding.dockHintOrder` | Drag an app to give it another place. |
| `ui.onboarding.overlaysHintKeys` | They appear when you press the volume or brightness keys. |
| `ui.onboarding.overlaysHintEdge` | Settings can also open them from the sides of the screen. |
| `ui.onboarding.doneHintSettings` | Settings is in Command Center. |
| `ui.onboarding.doneHintDock` | A right-click on the Dock has more options. |
| `ui.onboarding.doneHintQuit` | The Windows taskbar comes back whenever you quit Kiri. |
| `ui.onboarding.errorLoading` | The tour couldn't start: {{value1}} |
| `ui.onboarding.errorFinishing` | The tour couldn't close properly. Give it another try. {{value1}} |
| `ui.onboarding.errorAppearance` | The appearance is still the same. Give it another try. {{value1}} |
| `ui.onboarding.errorSaving` | Your choice wasn't saved. Give it another try. {{value1}} |

## Wi-Fi

| Reference key | English text |
| --- | --- |
| `ui.wifiPanel.enterpriseHint` | You sign in to this network through Windows. |
| `ui.wifiPanel.password` | Password |
| `ui.wifiPanel.forget` | Forget |
| `ui.wifiPanel.radioOff` | Wi-Fi is turned off |
| `ui.wifiPanel.locationHint` | To see the networks around you, let apps use your location in Windows. |
| `ui.wifiPanel.locationSettings` | Location settings |
| `ui.wifiPanel.searching` | Searching nearby… |
| `ui.wifiPanel.empty` | There are no networks nearby |
| `ui.wifiPanel.scan` | Search again |
| `ui.wifiPanel.openWindowsSettings` | Wi-Fi in Windows Settings |
| `ui.wifiPanel.wrongPassword` | Wrong password |
| `ui.wifiPanel.errorPasswordMissing` | This network has a password |
| `ui.wifiPanel.errorPasswordLength` | The password must have between 8 and 63 characters |
| `ui.wifiPanel.errorUseWindows` | Join this network from Windows Settings |
| `ui.wifiPanel.errorOutOfRange` | This network is too far away |
| `ui.wifiPanel.errorTimeout` | The network took too long to answer |
| `ui.wifiPanel.errorNoAdapter` | This PC has no Wi-Fi |
| `ui.wifiPanel.errorLocation` | Windows isn't sharing your location |
| `ui.wifiPanel.saved` | Saved |
| `ui.wifiPanel.secured` | Secured |

## Kinds of devices

| Reference key | English text |
| --- | --- |
| `ui.connectedDevices.needsCharging` | Needs charging |
| `ui.connectedDevices.thisPc` | This PC |
| `ui.connectedDevices.audio` | Audio |
| `ui.connectedDevices.phonesAndWatches` | Phones and watches |
| `ui.connectedDevices.accessories` | Accessories |
| `ui.connectedDevices.storageAndCameras` | Storage and cameras |
| `ui.connectedDevices.other` | Other |
| `ui.connectedDevices.leftBud` | L |
| `ui.connectedDevices.rightBud` | R |

## Device drawings

| Reference key | English text |
| --- | --- |
| `ui.deviceLooks.headphones` | Headphones |
| `ui.deviceLooks.earbuds` | Earbuds |
| `ui.deviceLooks.stemBuds` | Stem buds |
| `ui.deviceLooks.neckband` | Neckband |
| `ui.deviceLooks.speaker` | Speaker |
| `ui.deviceLooks.earbudsUsbC` | Earbuds (USB-C) |
| `ui.deviceLooks.wiredEarbuds` | Earbuds with cable |
| `ui.deviceLooks.microphone` | Microphone |

## Dock

| Reference key | English text |
| --- | --- |
| `ui.dock.countOpenWindows_one` | {{count}} open window |
| `ui.dock.countOpenWindows_other` | {{count}} open windows |
| `ui.dock.taskView` | Task view |
| `ui.dock.open` | Open |
| `ui.dock.eject` | Eject |
| `ui.dock.removeExtra` | Take out of the dock |
| `ui.dock.taskViewOpen` | See all windows |
| `ui.dock.taskViewHide` | Hide this button |
| `ui.dock.trayMenuValue1` | Tray menu {{value1}} |
| `ui.dock.trayMenu` | The app's own menu |
| `ui.dock.installedApps` | Installed Apps |
| `ui.dock.powerOptions` | Power Options |
| `ui.dock.deviceManager` | Device Manager |
| `ui.dock.networkConnections` | Network Connections |
| `ui.dock.diskManagement` | Disk Management |
| `ui.dock.computerManagement` | Computer Management |
| `ui.dock.taskManager` | Task Manager |
| `ui.dock.taskbarSettings` | Taskbar Settings |

## Windows folders in the dock

| Reference key | English text |
| --- | --- |
| `ui.dockExtras.desktop` | Desktop |
| `ui.dockExtras.downloads` | Downloads |
| `ui.dockExtras.documents` | Documents |
| `ui.dockExtras.pictures` | Pictures |
| `ui.dockExtras.music` | Music |
| `ui.dockExtras.videos` | Videos |

## About page

| Reference key | English text |
| --- | --- |
| `ui.aboutTab.author` | Unai Medina |
| `ui.aboutTab.exportFailed` | The copy couldn't be saved. Is the folder writable? |
| `ui.aboutTab.importFailed` | That file couldn't be read as Kiri settings. |

## Appearance page

| Reference key | English text |
| --- | --- |
| `ui.appearanceTab.edgeShine` | Edge shine |
| `ui.appearanceTab.reflectionsDesc` | A faint shine on the dock and notch. Your PC has less to draw without it. |

## Dock page

| Reference key | English text |
| --- | --- |
| `ui.dockTab.peekInstantDesc` | Touch the bottom of the screen and it appears |
| `ui.dockTab.peekDesc` | Hold the pointer at the bottom for {{dockEdgeDelay}} ms and it appears |
| `ui.dockTab.showBackgroundApps` | Background apps |
| `ui.dockTab.backgroundAppsDesc` | Leave an app in place when it closes its windows but goes on running |
| `ui.dockTab.appSeparator` | App separator |
| `ui.dockTab.dividerDesc` | A line between your pinned apps and the rest |
| `ui.dockTab.taskViewDesc` | A button next to Start that shows every open window |
| `ui.dockTab.dockExtras` | Dock extras |
| `ui.dockTab.extrasDesc` | A place in the dock for your files |
| `ui.dockTab.extrasManage` | Choose what to show |
| `ui.dockTab.extrasManageDesc` | Disks, folders and the Recycle Bin |
| `ui.dockTab.drives` | Drives |
| `ui.dockTab.drivesDesc` | Disks in your PC, USB drives and network drives in use |
| `ui.dockTab.recycleBin` | Recycle Bin |
| `ui.dockTab.recycleBinDesc` | Open or empty it from the dock |
| `ui.dockTab.specialFolders` | Special folders |
| `ui.dockTab.windowsFoldersDesc` | Downloads, Documents and others that Windows gives you |
| `ui.dockTab.customFolders` | Custom folders |
| `ui.dockTab.customFoldersDesc` | Any other folder you go to often |
| `ui.dockTab.removeFolder` | Remove folder |
| `ui.dockTab.addFolder` | Add folder… |
| `ui.dockTab.driveNotConnected` | {{letter}}: (not connected) |

## Example at the top of a page

| Reference key | English text |
| --- | --- |
| `ui.featurePreview.clock` | Clock |
| `ui.featurePreview.batteryAlert` | Battery alert |
| `ui.featurePreview.resting` | Resting |
| `ui.featurePreview.deviceAlert` | Device alert |
| `ui.featurePreview.usbAlertWakesTheNotch` | A USB alert wakes the notch, even when it is hidden. |
| `ui.featurePreview.pluggedIn` | Plugged in |
| `ui.featurePreview.24HourTime` | 24-hour time |
| `ui.featurePreview.12HourTime` | 12-hour time |
| `ui.featurePreview.alwaysVisible` | Always visible |
| `ui.featurePreview.dockOff` | Dock off |
| `ui.featurePreview.preview` | Preview |
| `ui.featurePreview.hidePreview` | Hide preview |
| `ui.featurePreview.showPreview` | Show preview |

## General page

| Reference key | English text |
| --- | --- |
| `ui.generalTab.setupGuide` | Setup guide |
| `ui.generalTab.tourDesc` | See the welcome tour once more |
| `ui.generalTab.openSetup` | Open setup |
| `ui.generalTab.tourNeedsSaving` | The tour can't open until your settings are saved. |

## Notch page

| Reference key | English text |
| --- | --- |
| `ui.notchTab.lastPanel` | One panel has to stay on |
| `ui.notchTab.peekDesc` | Hold the pointer at the top for {{notchEdgeDelay}} ms and it appears |
| `ui.notchTab.panels` | Panels |
| `ui.notchTab.mondayFirstCalendar` | Week starts on Monday |
| `ui.notchTab.weekStartDesc` | When off, weeks begin on Sunday |
| `ui.notchTab.commandCenter` | Command Center |
| `ui.notchTab.commandCenterDesc` | Wi-Fi, Bluetooth, sound and other switches |
| `ui.notchTab.system` | System |
| `ui.notchTab.systemPanelDesc` | How hard your PC is working. Click a system widget to open it. |
| `ui.notchTab.connectedDevices` | Connected devices |
| `ui.notchTab.devicesDesc` | What you have connected and how much battery it has left |
| `ui.notchTab.reopenLast` | Return to the last panel |
| `ui.notchTab.reopenLastDesc` | When off, the notch always opens the panel you pick below |
| `ui.notchTab.defaultPanel` | Default panel |
| `ui.notchTab.defaultPanelDesc` | The one you see first after a click on the notch |
| `ui.notchTab.musicOptions` | Music options |
| `ui.notchTab.musicDesc` | How the player looks |
| `ui.notchTab.shelf` | Shelf |
| `ui.notchTab.keepItems` | Keep items |
| `ui.notchTab.shelfKeepDesc` | Find your files on the shelf the next time you open Kiri |
| `ui.notchTab.chooseStatusWidgets` | Status widgets |
| `ui.notchTab.widgetsDesc` | Choose what goes on each side of the clock |

## Windows dialogs

| Reference key | English text |
| --- | --- |
| `ui.useSettings.folderDialogTitle` | Choose a folder for the dock |

## Settings

| Reference key | English text |
| --- | --- |
| `ui.settings.saveFailed` | Windows didn't let Kiri save that change, so it was undone. |
| `ui.settings.saveFailedDismiss` | Close this message |

## Battery details

| Reference key | English text |
| --- | --- |
| `ui.batteryTooltip.restMin` | {{rest}} min |
| `ui.batteryTooltip.hoursHr` | {{hours}} hr |
| `ui.batteryTooltip.hoursHrRestMin` | {{hours}} hr {{rest}} min |
| `ui.batteryTooltip.full` | Battery full ({{percent}}%) |
| `ui.batteryTooltip.value1PercentRemaining` | {{value1}} ({{percent}}%) remaining |
| `ui.batteryTooltip.percentRemaining` | {{percent}}% remaining |
| `ui.batteryTooltip.timeToFull` | Full in around {{value1}} |
| `ui.batteryTooltip.powerModeValue1` | Power mode: {{value1}} |
| `ui.batteryTooltip.energySaver` | Windows is saving energy |
| `ui.batteryTooltip.health` | Holds {{value1}}% of what it did when new |

## What the example shows

| Reference key | English text |
| --- | --- |
| `preview.on` | on |
| `preview.off` | off |
| `preview.remembered` | remembered |
| `preview.clock` | {{format}}. Starts with Windows: {{autostart}}. Dot for updates: {{indicator}} |
| `preview.battery` | Example at 15%. Warns below {{threshold}}% |
| `preview.theme` | {{theme}}, {{opacity}}% opaque, size {{scale}}%. Rounded screen: {{corners}} |
| `preview.resting` | {{mode}}: {{visibility}}. Weather: {{weather}}. Opens {{panel}} |
| `preview.edgeDelay` | appears after {{delay}} ms |
| `preview.music` | Music: {{enabled}}. Small: {{compact}}. Layout: {{layout}}. Glow: {{glow}} |
| `preview.dock` | {{mode}}. Icons alone: {{icons}}. Extras: {{position}}. Windows on hover: {{previews}} |
| `preview.dockMode` | {{mode}} mode |
| `preview.volume` | Volume: {{enabled}}. From the edge: {{edge}} |
| `preview.brightness` | Brightness: {{enabled}}. From the edge: {{edge}} |

## What the example shows → Panels

| Reference key | English text |
| --- | --- |
| `preview.panels.calendar` | Calendar |
| `preview.panels.command-center` | Command Center |
| `preview.panels.system` | System |
| `preview.panels.devices` | Devices |

## What the example shows → Themes

| Reference key | English text |
| --- | --- |
| `preview.themes.dark` | dark |
| `preview.themes.light` | light |
| `preview.themes.custom` | custom |
| `preview.themes.adaptive` | adaptive |

## Battery

| Reference key | English text |
| --- | --- |
| `battery.pluggedCharging` | Battery at {{percent}}%, charging |
| `battery.pluggedNotCharging` | Battery at {{percent}}%, plugged in but not charging |
