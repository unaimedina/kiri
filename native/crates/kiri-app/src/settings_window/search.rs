//! Settings search (no UI framework): which tabs match a query. Each tab is indexed by the i18n keys of
//! the labels and descriptions it renders, translated at search time, so the search works in
//! every language. Matching folds case and diacritics, and every word of the query must occur
//! somewhere in the tab (its title or any of its rows).
use super::model::Tab;

/// The message keys a tab renders (group titles, row labels and descriptions, choices).
pub fn index_keys(tab: Tab) -> &'static [&'static str] {
    match tab {
        Tab::General => &[
            "settings.groups.app",
            "settings.groups.hardware",
            "settings.groups.system",
            "settings.general.language",
            "settings.general.languageFallbackDesc",
            "settings.general.launchAtLogin",
            "settings.general.launchAtLoginDesc",
            "settings.general.followCursorMonitor",
            "settings.general.followCursorMonitorDesc",
            "settings.general.time24h",
            "settings.general.time24hDesc",
            "settings.general.updateIndicator",
            "settings.general.updateIndicatorDesc",
            "settings.general.batteryModule",
            "settings.general.batteryModuleDesc",
            "settings.general.brightnessModule",
            "settings.general.brightnessModuleDesc",
            "settings.general.lowBattery",
            "settings.general.lowBatteryDesc",
            "settings.general.restart",
            "settings.general.restartDesc",
            "settings.general.quit",
            "settings.general.quitDesc",
            "settings.general.reset",
            "settings.general.resetDesc",
            "ui.generalTab.setupGuide",
            "ui.generalTab.replaySetupAndTheQuickGuide",
            "ui.generalTab.openSetup",
        ],
        Tab::Appearance => &[
            "settings.groups.theme",
            "settings.groups.display",
            "settings.appearance.themeMode",
            "settings.appearance.themeModeDesc",
            "settings.appearance.themeAdaptive",
            "settings.appearance.themeLight",
            "settings.appearance.themeDark",
            "settings.appearance.themeCustom",
            "settings.appearance.customColor",
            "settings.appearance.customColorDesc",
            "settings.appearance.opacity",
            "settings.appearance.opacityDesc",
            "settings.appearance.saturation",
            "settings.appearance.saturationDesc",
            "settings.appearance.brightness",
            "settings.appearance.brightnessDesc",
            "settings.appearance.corners",
            "settings.appearance.cornersDesc",
            "settings.appearance.scale",
            "settings.appearance.scaleDesc",
            "ui.appearanceTab.edgeShine",
            "ui.appearanceTab.softReflectionsAroundTheDockAndNotchTurnOffIf",
        ],
        Tab::Notch => &[
            "settings.groups.widgets",
            "settings.groups.weather",
            "settings.notch.behavior",
            "settings.notch.behaviorDesc",
            "settings.notch.peekDelay",
            "settings.notch.compact",
            "settings.notch.compactDesc",
            "settings.notch.compactGlow",
            "settings.notch.compactGlowDesc",
            "settings.notch.ambience",
            "settings.notch.ambienceDesc",
            "settings.notch.mediaLayout",
            "settings.notch.mediaLayoutDesc",
            "settings.notch.music",
            "settings.notch.musicDesc",
            "settings.notch.calendar",
            "settings.notch.calendarDesc",
            "settings.notch.timerSound",
            "settings.notch.timerSoundDesc",
            "settings.notch.weather",
            "settings.widgets.battery",
            "settings.widgets.cpu",
            "settings.widgets.disk",
            "settings.widgets.net",
            "settings.widgets.ram",
            "settings.widgets.weather",
            "ui.notchTab.panels",
            "ui.notchTab.defaultPanel",
            "ui.notchTab.openThisPanelWhenYouClickTheNotch",
            "ui.notchTab.rememberLastPanel",
            "ui.notchTab.reopenThePanelYouLastUsedTurnOffToChoose",
            "ui.notchTab.chooseStatusWidgets",
            "ui.notchTab.arrangeWhatAppearsBesideTheClock",
            "ui.notchTab.layoutAndVisualEffects",
            "ui.notchTab.musicOptions",
            "ui.notchTab.mondayFirstCalendar",
            "ui.notchTab.startEachWeekOnMondayInsteadOfSunday",
            "ui.notchTab.shelf",
            "ui.notchTab.keepItems",
            "ui.notchTab.keepShelfItemsAfterAppCloses",
            "ui.notchTab.system",
            "ui.notchTab.systemPanelDesc",
            "ui.notchTab.commandCenter",
            "ui.notchTab.quickTogglesWiFiAndBluetooth",
            "ui.notchTab.connectedDevices",
            "ui.notchTab.batteriesAndAudioOfYourConnectedDevices",
        ],
        Tab::Dock => &[
            "settings.groups.dock",
            "settings.dock.enabled",
            "settings.dock.enabledDesc",
            "settings.dock.behavior",
            "settings.dock.behaviorDesc",
            "settings.dock.adaptive",
            "settings.dock.adaptiveDesc",
            "settings.dock.iconOnly",
            "settings.dock.iconOnlyDesc",
            "settings.dock.iconSize",
            "settings.dock.iconSizeDesc",
            "settings.dock.previews",
            "settings.dock.previewsDesc",
            "settings.dock.winNumber",
            "settings.dock.winNumberDesc",
            "settings.dock.showHiddenIcons",
            "settings.dock.showHiddenIconsDesc",
            "settings.dock.runDialog",
            "settings.dock.runDialogDesc",
            "ui.dock.taskView",
            "ui.dockTab.showTheTaskViewButtonBesideStart",
            "ui.dockTab.appSeparator",
            "ui.dockTab.showADividerBeforeUnpinnedApps",
            "ui.dockTab.showBackgroundApps",
            "ui.dockTab.keepAppsInTheDockWhenTheyCloseToThe",
            "ui.dockTab.dockExtras",
            "ui.dockTab.drivesFoldersAndRecycleBin",
            "ui.dockTab.showDrivesFoldersAndTheRecycleBinBesideTheApps",
            "ui.dockTab.manageDockExtras",
            "ui.dockTab.drives",
            "ui.dockTab.fixedRemovableAndConnectedNetworkDrives",
            "ui.dockTab.specialFolders",
            "ui.dockTab.customFolders",
            "ui.dockTab.addAnyFolderToTheExtrasSection",
            "ui.dockTab.pickTheFoldersThatAppearInTheExtras",
            "ui.dockTab.recycleBin",
            "ui.dockTab.showTheRecycleBinInTheExtras",
        ],
        Tab::StartMenu => &[
            "settings.groups.startMenu",
            "settings.dock.customStartMenu",
            "settings.dock.customStartMenuDesc",
            "settings.startMenu.allView",
            "settings.startMenu.allViewDesc",
            "settings.startMenu.folders",
            "settings.startMenu.foldersDesc",
            "settings.startMenu.shortcuts",
            "settings.startMenu.shortcutsDesc",
            "settings.dock.startIcon",
            "settings.dock.startIconDesc",
        ],
        Tab::Overlays => &[
            "settings.groups.overlays",
            "settings.overlays.volume",
            "settings.overlays.volumeDesc",
            "settings.overlays.volumeEdge",
            "settings.overlays.volumeEdgeDesc",
            "settings.overlays.brightness",
            "settings.overlays.brightnessDesc",
            "settings.overlays.brightnessEdge",
            "settings.overlays.brightnessEdgeDesc",
        ],
        Tab::Integrations => &[
            "integrations.agents",
            "integrations.agentsDescription",
            "integrations.calendars",
            "integrations.calendarsDescription",
            "agentIntegrations.group",
            "agentIntegrations.title",
            "agentIntegrations.description",
            "agentIntegrations.connectGroup",
        ],
        Tab::Shortcuts => &[
            "settings.shortcuts.title",
            "settings.shortcuts.description",
            "settings.shortcuts.open",
            "settings.shortcuts.reload",
            "settings.shortcuts.list",
            "settings.shortcuts.emptyTitle",
            "settings.shortcuts.emptyDesc",
            "settings.shortcuts.createExample",
        ],
        Tab::About => &[
            "settings.groups.updates",
            "settings.groups.data",
            "settings.about.version",
            "settings.about.currentVersion",
            "settings.about.autoUpdate",
            "settings.about.autoUpdateDesc",
            "settings.about.installDesc",
            "settings.about.exportDesc",
            "settings.about.importDesc",
            "settings.about.madeBy",
            "settings.dialogs.exportTitle",
            "settings.dialogs.importTitle",
        ],
    }
}

/// Names a tab shows that are not translated (products, the app itself).
pub fn index_terms(tab: Tab) -> &'static [&'static str] {
    match tab {
        Tab::Integrations => &["Claude Code", "Codex", "OpenCode"],
        Tab::About => &["Kiri"],
        _ => &[],
    }
}

/// Lowercases and strips diacritics (`É` → `e`, `ç` → `c`, `ß` → `ss`, `ё` → `е`) so a query
/// matches however it is typed. Placeholders (`{{name}}`) are dropped.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        push_folded(&mut out, &rest[..start]);
        match rest[start..].find("}}") {
            Some(end) => rest = &rest[start + end + 2..],
            None => {
                rest = &rest[start..];
                break;
            }
        }
    }
    push_folded(&mut out, rest);
    out
}

fn push_folded(out: &mut String, text: &str) {
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => out.push('a'),
            'ç' | 'ć' | 'č' => out.push('c'),
            'ď' | 'đ' => out.push('d'),
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => out.push('e'),
            'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' | 'ı' => out.push('i'),
            'ł' => out.push('l'),
            'ñ' | 'ń' | 'ň' => out.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => out.push('o'),
            'ř' => out.push('r'),
            'ś' | 'š' | 'ş' => out.push('s'),
            'ť' | 'ţ' => out.push('t'),
            'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' | 'ų' => out.push('u'),
            'ý' | 'ÿ' => out.push('y'),
            'ź' | 'ż' | 'ž' => out.push('z'),
            'ß' => out.push_str("ss"),
            'æ' => out.push_str("ae"),
            'œ' => out.push_str("oe"),
            'ё' => out.push('е'),
            // Typographic apostrophes and dashes match the plain ones people type.
            '’' | '‘' => out.push('\''),
            '–' | '—' => out.push('-'),
            // Combining marks left over from decomposed input.
            '\u{0300}'..='\u{036f}' => {}
            c => out.push(c),
        }
    }
}

/// The query's words, folded; empty when there is nothing to search for.
pub fn query_words(query: &str) -> Vec<String> {
    fold(query).split_whitespace().map(str::to_owned).collect()
}

/// Whether every word occurs in at least one of `texts` (already folded with [`fold`]).
pub fn matches(words: &[String], texts: &[String]) -> bool {
    words
        .iter()
        .all(|w| texts.iter().any(|text| text.contains(w.as_str())))
}

/// The tabs that match `query`, in sidebar order. `translate` turns a message key into the
/// current locale's text. An empty query matches every tab.
pub fn matching_tabs(query: &str, translate: impl Fn(&str) -> String) -> Vec<Tab> {
    let words = query_words(query);
    if words.is_empty() {
        return Tab::ALL.to_vec();
    }
    Tab::ALL
        .into_iter()
        .filter(|&tab| {
            let texts: Vec<String> = std::iter::once(translate(&tab.label_key()))
                .chain(index_keys(tab).iter().map(|k| translate(k)))
                .map(|s| fold(&s))
                .chain(index_terms(tab).iter().map(|s| fold(s)))
                .collect();
            matches(&words, &texts)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny catalogue standing in for `t!`.
    fn english(key: &str) -> String {
        match key {
            "settings.tabs.general" => "General",
            "settings.tabs.appearance" => "Appearance",
            "settings.tabs.notch" => "Notch",
            "settings.tabs.dock" => "Dock",
            "settings.tabs.startMenu" => "Start menu",
            "settings.tabs.overlays" => "Overlays",
            "settings.tabs.integrations" => "Integrations",
            "settings.tabs.shortcuts" => "Shortcuts",
            "settings.tabs.about" => "About",
            "settings.general.launchAtLogin" => "Launch at login",
            "settings.appearance.opacity" => "Opacity",
            "settings.overlays.volume" => "Volume HUD",
            "settings.notch.weather" => "Weather in {{place}}",
            "ui.dockTab.recycleBin" => "Recycle Bin",
            _ => "",
        }
        .to_owned()
    }

    fn spanish(key: &str) -> String {
        match key {
            "settings.tabs.appearance" => "Apariencia",
            "settings.appearance.opacity" => "Opacidad",
            "settings.general.launchAtLogin" => "Iniciar al encender el equipo",
            "settings.tabs.notch" => "Isla",
            "settings.notch.calendar" => "Calendario en la isla",
            _ => "",
        }
        .to_owned()
    }

    #[test]
    fn folds_case_and_diacritics() {
        assert_eq!(fold("Économie ÇA Straße"), "economie ca strasse");
        assert_eq!(fold("Ёлка"), "елка");
        assert_eq!(fold("Cafe\u{0301}"), "cafe");
        assert_eq!(fold("Agents’ — {{count}} items"), "agents' -  items");
    }

    #[test]
    fn empty_query_shows_every_tab() {
        assert_eq!(matching_tabs("", english), Tab::ALL.to_vec());
        assert_eq!(matching_tabs("   ", english), Tab::ALL.to_vec());
    }

    #[test]
    fn matches_titles_and_rows() {
        assert_eq!(matching_tabs("dock", english), vec![Tab::Dock]);
        assert_eq!(matching_tabs("OPACITY", english), vec![Tab::Appearance]);
        assert_eq!(matching_tabs("recycle", english), vec![Tab::Dock]);
        assert_eq!(matching_tabs("login", english), vec![Tab::General]);
        assert_eq!(matching_tabs("codex", english), vec![Tab::Integrations]);
    }

    #[test]
    fn every_word_must_match_somewhere_in_the_tab() {
        assert_eq!(matching_tabs("notch weather", english), vec![Tab::Notch]);
        assert_eq!(matching_tabs("volume hud", english), vec![Tab::Overlays]);
        assert!(matching_tabs("volume opacity", english).is_empty());
        assert!(matching_tabs("zzz", english).is_empty());
    }

    #[test]
    fn placeholders_are_not_searchable() {
        assert!(matching_tabs("place", english).is_empty());
    }

    #[test]
    fn searches_the_current_language_without_accents() {
        assert_eq!(matching_tabs("calendario isla", spanish), vec![Tab::Notch]);
        assert_eq!(matching_tabs("OPACIDAD", spanish), vec![Tab::Appearance]);
        assert_eq!(matching_tabs("iniciar", spanish), vec![Tab::General]);
    }

    #[test]
    fn index_keys_exist_in_the_english_catalogue() {
        let en: serde_json::Value =
            serde_json::from_str(include_str!("../../../../../src/i18n/locales/en.json"))
                .expect("en.json parses");
        for tab in Tab::ALL {
            for key in index_keys(tab) {
                let value = key.split('.').try_fold(&en, |v, part| v.get(part));
                assert!(
                    value.is_some_and(|v| v.is_string()),
                    "{key} is not an English message"
                );
            }
        }
    }
}
