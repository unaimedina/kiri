import {
	getLocale,
	normalizeLanguageSetting,
	resolveLanguage,
	setLocale,
	t,
	useTranslation,
	type LanguageSetting
} from "../i18n";
import { useState, useEffect, useCallback, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen, emit } from "@tauri-apps/api/event";
import { enable, disable, isEnabled } from "@tauri-apps/plugin-autostart";
import { getVersion } from "@tauri-apps/api/app";
import type { UpdateCheckResult } from "../updater";
import { useSettingsSync } from "../hooks/useSettingsSync";
import { reloadIfMirrorWasStale } from "../hooks/settingsMirror";
import { hexToHsl } from "../theme";
import { waitForPendingSaves } from "./pendingSaves";
import {
	addCustomFolder,
	removeCustomFolder,
	toggleEnabledFolder,
	toggleHiddenDrive,
	DEFAULT_ENABLED_FOLDERS
} from "../dockExtras";
import type { WidgetConfig } from "./types";
import {
	MODULE_KEYS,
	useHardwareModules,
	type HardwareModule,
	type ModuleMode
} from "../hooks/useHardwareModules";

function readBool(val: string | null): boolean {
	return val === "true";
}

/** The notch panels a click can open. */
export type NotchPanelChoice = "calendar" | "command-center" | "devices" | "system";

function asPanelChoice(val: unknown): NotchPanelChoice {
	return val === "command-center" || val === "devices" || val === "system" ? val : "calendar";
}

export function useSettings() {
	useTranslation();
	const [isLoaded, setIsLoaded] = useState(false);
	const [saveError, setSaveError] = useState(
		() => sessionStorage.getItem("kiri-settings-save-error") !== null
	);
	const [saveErrorDetail, setSaveErrorDetail] = useState(
		() => sessionStorage.getItem("kiri-settings-save-error-detail") || ""
	);
	const saveQueue = useRef<Promise<void>>(Promise.resolve());
	const saveFailed = useRef(false);
	const flushPendingSaves = useCallback(async () => {
		await waitForPendingSaves(() => saveQueue.current);
		return !saveFailed.current;
	}, []);
	const [autostart, setAutostart] = useState(false);
	const [agentAlertsEnabled, setAgentAlertsEnabled] = useState(() => localStorage.getItem("kiri-agent-alerts-enabled") !== "false");
	useEffect(() => {
		const unlisten = listen<boolean>("autostart-changed", ({ payload }) => setAutostart(payload));
		return () => {
			void unlisten.then((stop) => stop());
		};
	}, []);
	const [weatherEnabled, setWeatherEnabled] = useState(true);
	const [calendarMondayFirst, setCalendarMondayFirst] = useState(false);
	const [calendarEnabled, setCalendarEnabled] = useState(true);
	const [controlsPanelEnabled, setControlsPanelEnabled] = useState(true);
	const [devicesPanelEnabled, setDevicesPanelEnabled] = useState(false);
	const [systemPanelEnabled, setSystemPanelEnabled] = useState(false);
	const [timerSoundEnabled, setTimerSoundEnabled] = useState(
		() => localStorage.getItem("kiri-timer-sound-enabled") !== "false"
	);
	const [musicModeEnabled, setMusicModeEnabled] = useState(true);
	const [notchRememberPanel, setNotchRememberPanel] = useState(
		() =>
			(localStorage.getItem("kiri-notch-remember-panel") ??
				localStorage.getItem("kiri-notch-click-to-open")) !== "false"
	);
	const [notchDefaultPanel, setNotchDefaultPanel] = useState<NotchPanelChoice>(() =>
		asPanelChoice(localStorage.getItem("kiri-notch-default-panel"))
	);
	const [musicCompactNotch, setMusicCompactNotch] = useState(true);
	const [shelfPersist, setShelfPersist] = useState(
		() => localStorage.getItem("kiri-shelf-persist") === "true"
	);
	const [volumeOverlayEnabled, setVolumeOverlayEnabled] = useState(true);
	const [volumeEdgeEnabled, setVolumeEdgeEnabled] = useState(
		() => localStorage.getItem("kiri-volume-edge-enabled") !== "false"
	);
	const [brightnessOverlayEnabled, setBrightnessOverlayEnabled] = useState(
		() => localStorage.getItem("kiri-brightness-overlay-enabled") !== "false"
	);
	const [brightnessEdgeEnabled, setBrightnessEdgeEnabled] = useState(
		() => localStorage.getItem("kiri-brightness-edge-enabled") !== "false"
	);
	const [mediaAmbienceEnabled, setMediaAmbienceEnabled] = useState(true);
	const [mediaCompactGlowEnabled, setMediaCompactGlowEnabled] = useState(true);
	const [mediaLayout, setMediaLayout] = useState<"classic" | "compact">(
		() => (localStorage.getItem("kiri-media-layout") as "classic" | "compact") || "classic"
	);
	const [cornersEnabled, setCornersEnabled] = useState(
		() => localStorage.getItem("kiri-corners-enabled") === "true"
	);
	const [edgeShineEnabled, setEdgeShineEnabled] = useState(
		() => localStorage.getItem("kiri-edge-shine-enabled") !== "false"
	);
	const [showUpdateIndicator, setShowUpdateIndicator] = useState(
		() => localStorage.getItem("kiri-show-update-indicator") !== "false"
	);
	const [timeFormat24h, setTimeFormat24h] = useState(
		() => localStorage.getItem("kiri-time-format-24h") === "true"
	);
	const [tempUnitFahrenheit, setTempUnitFahrenheit] = useState(false);
	const [cityName, setCityName] = useState("");
	const [citySearchResults, setCitySearchResults] = useState<
		Array<{ name: string; country: string; latitude: number; longitude: number }>
	>([]);
	const [showCityDropdown, setShowCityDropdown] = useState(false);
	const [statusWidgets, setStatusWidgets] = useState<WidgetConfig>({
		left: ["weather"],
		right: ["battery"]
	});
	const [dockEnabled, setDockEnabled] = useState(true);
	const [dockPreviewEnabled, setDockPreviewEnabled] = useState(true);
	const [dockIconOnly, setDockIconOnly] = useState(
		() => localStorage.getItem("kiri-dock-icon-only") === "true"
	);
	const [dockShowBackgroundApps, setDockShowBackgroundApps] = useState(
		() => localStorage.getItem("kiri-dock-show-background-apps") !== "false"
	);
	const [dockShowHiddenIcons, setDockShowHiddenIcons] = useState(
		() => localStorage.getItem("kiri-dock-show-hidden-icons") === "true"
	);
	const [dockSeparatorEnabled, setDockSeparatorEnabled] = useState(
		() => localStorage.getItem("kiri-dock-separator-enabled") !== "false"
	);
	const [startIcon, setStartIcon] = useState(
		() => localStorage.getItem("kiri-start-icon") || "default"
	);
	const [dockAdaptive, setDockAdaptive] = useState(
		() => localStorage.getItem("kiri-dock-adaptive") === "true"
	);
	const [dockWinNumberEnabled, setDockWinNumberEnabled] = useState(
		() => localStorage.getItem("kiri-dock-win-number-enabled") !== "false"
	);
	const [startMenuEnabled, setStartMenuEnabled] = useState(
		() => localStorage.getItem("kiri-start-menu-enabled") !== "false"
	);
	const [dockExtrasPosition, setDockExtrasPosition] = useState(
		() => localStorage.getItem("kiri-dock-extras-position") || "off"
	);
	const [dockExtrasDrives, setDockExtrasDrives] = useState(
		() => localStorage.getItem("kiri-dock-extras-drives") !== "false"
	);
	const [dockExtrasHiddenDrives, setDockExtrasHiddenDrives] = useState(
		() => localStorage.getItem("kiri-dock-extras-hidden-drives") || ""
	);
	const [dockExtrasRecycleBin, setDockExtrasRecycleBin] = useState(
		() => localStorage.getItem("kiri-dock-extras-recycle-bin") !== "false"
	);
	// Off unless turned on, so existing docks don't change.
	const [dockTaskView, setDockTaskView] = useState(
		() => localStorage.getItem("kiri-dock-task-view") === "true"
	);
	const [dockExtrasFolders, setDockExtrasFolders] = useState(
		() => localStorage.getItem("kiri-dock-extras-folders") ?? DEFAULT_ENABLED_FOLDERS
	);
	const [dockExtrasCustomFolders, setDockExtrasCustomFolders] = useState(
		() => localStorage.getItem("kiri-dock-extras-custom-folders") || "[]"
	);
	const [dockMode, setDockMode] = useState(() => {
		// "smart" is the fresh-install default — keep in step with App.tsx,
		// Dock.tsx, and the backend fallback in commands.rs.
		const raw = localStorage.getItem("kiri-dock-mode") || "smart";
		return raw === "auto-hide" ? "smart" : raw;
	});
	const [dockEdgeDelay, setDockEdgeDelay] = useState(() => {
		const val = localStorage.getItem("kiri-dock-edge-delay");
		return val !== null ? parseInt(val) : 200;
	});
	const [notchMode, setNotchMode] = useState("fixed");
	const [notchEdgeDelay, setNotchEdgeDelay] = useState(() => {
		const val = localStorage.getItem("kiri-notch-edge-delay");
		return val !== null ? parseInt(val) : 200;
	});
	const [lowBatteryThreshold, setLowBatteryThreshold] = useState(20);
	const [updateStatus, setUpdateStatus] = useState<
		"idle" | "checking" | "available" | "uptodate" | "error" | "downloading" | "installing"
	>("idle");
	const [updateVersion, setUpdateVersion] = useState("");
	const [appVersion, setAppVersion] = useState("");
	const [autoUpdate, setAutoUpdate] = useState(
		() => localStorage.getItem("kiri-auto-update") === "true"
	);
	const [scale, setScale] = useState(() =>
		parseFloat(localStorage.getItem("kiri-scale") || "1.0")
	);
	const [themeMode, setThemeMode] = useState(
		() => localStorage.getItem("kiri-theme-mode") || "dark"
	);
	const [themeColor, setThemeColor] = useState(
		() => localStorage.getItem("kiri-theme-color") || "#007aff"
	);
	const [themeOpacity, setThemeOpacity] = useState(() => {
		const val = localStorage.getItem("kiri-theme-opacity");
		return val !== null ? parseFloat(val) : 0.8;
	});
	const [themeSaturation, setThemeSaturation] = useState(() => {
		const val = localStorage.getItem("kiri-theme-saturation");
		return val !== null ? parseFloat(val) : 0.5;
	});
	const [themeBrightness, setThemeBrightness] = useState(() => {
		const val = localStorage.getItem("kiri-theme-brightness");
		return val !== null ? parseFloat(val) : 0.15;
	});
	const [exportStatus, setExportStatus] = useState<"idle" | "exporting" | "success" | "error">(
		"idle"
	);
	const [importStatus, setImportStatus] = useState<"idle" | "importing" | "success" | "error">(
		"idle"
	);
	const [language, setLanguage] = useState<LanguageSetting>(() =>
		normalizeLanguageSetting(localStorage.getItem("kiri-language"))
	);

	// ── Load all settings from backend + localStorage ──
	const loadAllSettings = useCallback(async () => {
		try {
			const settings: Record<string, string> = await invoke("load_settings");
			if (await reloadIfMirrorWasStale(settings)) return;
			const getVal = (key: string) => {
				const val = settings[key];
				if (val !== undefined && val !== null) return String(val);
				return localStorage.getItem(key);
			};

			const apply = <T>(
				val: string | null,
				setter: (v: T) => void,
				transform: (v: string) => T
			) => {
				if (val !== null) setter(transform(val));
			};

			apply(getVal("kiri-weather-enabled"), setWeatherEnabled, readBool);
			apply(getVal("kiri-agent-alerts-enabled"), setAgentAlertsEnabled, readBool);
			apply(getVal("kiri-calendar-enabled"), setCalendarEnabled, readBool);
			apply(getVal("kiri-calendar-monday-first"), setCalendarMondayFirst, readBool);
			apply(getVal("kiri-notch-command-center-enabled"), setControlsPanelEnabled, readBool);
			apply(getVal("kiri-notch-devices-enabled"), setDevicesPanelEnabled, readBool);
			apply(getVal("kiri-notch-system-enabled"), setSystemPanelEnabled, readBool);
			apply(getVal("kiri-timer-sound-enabled"), setTimerSoundEnabled, readBool);
			apply(getVal("kiri-music-mode-enabled"), setMusicModeEnabled, readBool);
			apply(
				getVal("kiri-notch-remember-panel") ?? getVal("kiri-notch-click-to-open"),
				setNotchRememberPanel,
				readBool
			);
			apply(getVal("kiri-notch-default-panel"), setNotchDefaultPanel, asPanelChoice);
			apply(getVal("kiri-music-compact-notch"), setMusicCompactNotch, readBool);
			apply(getVal("kiri-shelf-persist"), setShelfPersist, readBool);
			apply(getVal("kiri-volume-overlay-enabled"), setVolumeOverlayEnabled, readBool);
			apply(getVal("kiri-brightness-overlay-enabled"), setBrightnessOverlayEnabled, readBool);
			apply(getVal("kiri-media-ambience-enabled"), setMediaAmbienceEnabled, readBool);
			apply(getVal("kiri-media-compact-glow-enabled"), setMediaCompactGlowEnabled, readBool);
			apply(getVal("kiri-corners-enabled"), setCornersEnabled, readBool);
			setEdgeShineEnabled(getVal("kiri-edge-shine-enabled") !== "false");
			apply(getVal("kiri-time-format-24h"), setTimeFormat24h, readBool);
			apply(getVal("kiri-show-update-indicator"), setShowUpdateIndicator, readBool);
			apply(getVal("kiri-auto-update"), setAutoUpdate, readBool);
			apply(getVal("kiri-volume-edge-enabled"), setVolumeEdgeEnabled, readBool);
			apply(getVal("kiri-brightness-edge-enabled"), setBrightnessEdgeEnabled, readBool);
			apply(getVal("kiri-dock-enabled"), setDockEnabled, readBool);
			apply(getVal("kiri-dock-preview-enabled"), setDockPreviewEnabled, readBool);
			setDockShowBackgroundApps(getVal("kiri-dock-show-background-apps") !== "false");
			setDockShowHiddenIcons(getVal("kiri-dock-show-hidden-icons") === "true");
			apply(getVal("kiri-dock-icon-only"), setDockIconOnly, readBool);
			apply(getVal("kiri-dock-separator-enabled"), setDockSeparatorEnabled, readBool);
			apply(getVal("kiri-start-icon"), setStartIcon, (v) => v);
			apply(getVal("kiri-dock-adaptive"), setDockAdaptive, readBool);
			apply(getVal("kiri-dock-win-number-enabled"), setDockWinNumberEnabled, readBool);
			apply(getVal("kiri-start-menu-enabled"), setStartMenuEnabled, readBool);
			apply(getVal("kiri-dock-extras-position"), setDockExtrasPosition, (v) => v);
			apply(getVal("kiri-dock-extras-drives"), setDockExtrasDrives, readBool);
			apply(getVal("kiri-dock-extras-recycle-bin"), setDockExtrasRecycleBin, readBool);
			apply(getVal("kiri-dock-task-view"), setDockTaskView, readBool);
			apply(getVal("kiri-dock-extras-hidden-drives"), setDockExtrasHiddenDrives, (v) => v);
			apply(getVal("kiri-dock-extras-folders"), setDockExtrasFolders, (v) => v);
			apply(getVal("kiri-dock-extras-custom-folders"), setDockExtrasCustomFolders, (v) => v);

			apply(getVal("kiri-temp-unit"), setTempUnitFahrenheit, (v) => v === "fahrenheit");
			apply(getVal("kiri-scale"), setScale, parseFloat);
			apply(getVal("kiri-low-battery-threshold"), setLowBatteryThreshold, parseInt);

			apply(getVal("kiri-notch-mode"), setNotchMode, (v) => (v === "auto-hide" ? "smart" : v));
			apply(getVal("kiri-notch-edge-delay"), setNotchEdgeDelay, parseInt);
			apply(getVal("kiri-dock-mode"), setDockMode, (v) => (v === "auto-hide" ? "smart" : v));
			apply(getVal("kiri-dock-edge-delay"), setDockEdgeDelay, parseInt);

			const savedCity = getVal("kiri-weather-city");
			if (savedCity) setCityName(savedCity);

			const savedLanguage = normalizeLanguageSetting(getVal("kiri-language"));
			setLanguage(savedLanguage);
			setLocale(resolveLanguage(savedLanguage));

			apply(getVal("kiri-theme-mode"), setThemeMode, (v) => v);
			apply(getVal("kiri-theme-color"), setThemeColor, (v) => v);
			apply(getVal("kiri-theme-opacity"), setThemeOpacity, parseFloat);
			apply(getVal("kiri-theme-saturation"), setThemeSaturation, parseFloat);
			apply(getVal("kiri-theme-brightness"), setThemeBrightness, parseFloat);

			const widgetsVal = getVal("kiri-status-widgets");
			if (widgetsVal) {
				try {
					const parsed = JSON.parse(widgetsVal);
					if (parsed && Array.isArray(parsed.left) && Array.isArray(parsed.right)) {
						setStatusWidgets(parsed);
					}
				} catch {}
			}
		} catch (e) {
			console.error("Failed to load settings:", e);
		}
		// Also reveal the controls on failure, so a load error cannot trap the
		// user behind the opening indicator. A stale-mirror reload returns above.
		setIsLoaded(true);
	}, []);

	// The file write is authoritative. Serialize controls that change several
	// settings, and update the local mirror only after the backend confirms the
	// write. A failed save reloads the page from persisted values and leaves a
	// visible error instead of keeping an optimistic control value on screen.
	const saveSetting = (key: string, value: string | null): Promise<boolean> => {
		const operation = saveQueue.current.then(async () => {
			if (saveFailed.current) return false;
			try {
				await invoke<void>("save_setting", { key, value });
			} catch (error) {
				console.error(`Failed to save ${key}:`, error);
				saveFailed.current = true;
				sessionStorage.setItem("kiri-settings-save-error", "true");
				sessionStorage.setItem("kiri-settings-save-error-detail", String(error));
				setSaveErrorDetail(String(error));
				setSaveError(true);
				window.setTimeout(() => window.location.reload(), 0);
				return false;
			}
			try {
				if (value === null) localStorage.removeItem(key);
				else localStorage.setItem(key, value);
				sessionStorage.removeItem("kiri-settings-save-error");
				sessionStorage.removeItem("kiri-settings-save-error-detail");
			} catch (error) {
				// The file is saved; a mirror failure must not be reported as a failed write.
				console.warn("Settings mirror update failed:", error);
			}
			setSaveError(false);
			return true;
		});
		saveQueue.current = operation.then(() => {});
		return operation;
	};

	// Notch and dock move to the monitor the pointer rests on.
	const [followCursorMonitor, setFollowCursorMonitor] = useState(
		() => localStorage.getItem("kiri-follow-cursor-monitor") !== "false"
	);
	useSettingsSync({
		"kiri-follow-cursor-monitor": {
			set: (v) => setFollowCursorMonitor(v !== false && v !== "false"),
			defaultValue: "true"
		}
	});
	const toggleFollowCursorMonitor = () => {
		const next = !followCursorMonitor;
		setFollowCursorMonitor(next);
		void saveSetting("kiri-follow-cursor-monitor", String(next));
	};

	// Laptop-only modules (battery, brightness): auto / forced on / off.
	const hardware = useHardwareModules();
	const setModuleMode = (module: HardwareModule, mode: ModuleMode) => {
		void saveSetting(MODULE_KEYS[module], mode);
	};

	// Coordinates only need the backend settings file. Keep them out of the
	// browser's localStorage mirror while preserving the same queued/error path.
	const saveLocation = (
		key: "kiri-weather-lat" | "kiri-weather-lon",
		value: string | null
	): Promise<boolean> => {
		const operation = saveQueue.current.then(async () => {
			if (saveFailed.current) return false;
			try {
				await invoke<void>("save_setting", { key, value });
			} catch (error) {
				console.error(`Failed to save ${key}:`, error);
				saveFailed.current = true;
				sessionStorage.setItem("kiri-settings-save-error", "true");
				sessionStorage.setItem("kiri-settings-save-error-detail", String(error));
				setSaveErrorDetail(String(error));
				setSaveError(true);
				window.setTimeout(() => window.location.reload(), 0);
				return false;
			}
			try {
				localStorage.removeItem(key);
				sessionStorage.removeItem("kiri-settings-save-error");
				sessionStorage.removeItem("kiri-settings-save-error-detail");
			} catch (error) {
				console.warn("Settings mirror cleanup failed:", error);
			}
			setSaveError(false);
			return true;
		});
		saveQueue.current = operation.then(() => {});
		return operation;
	};

	const dismissSaveError = () => {
		sessionStorage.removeItem("kiri-settings-save-error");
		sessionStorage.removeItem("kiri-settings-save-error-detail");
		setSaveErrorDetail("");
		setSaveError(false);
	};

	// ── Initialize on mount ──
	useEffect(() => {
		loadAllSettings();

		isEnabled()
			.then(setAutostart)
			.catch(() => {});

		getVersion()
			.then((ver) => setAppVersion(ver || "3.1.2"))
			.catch(() => setAppVersion("3.1.2"));

		checkForUpdates(false);
	}, []);

	// ── Sync settings from other windows ──
	useSettingsSync({
		"kiri-agent-alerts-enabled": setAgentAlertsEnabled,
		"kiri-dock-mode": setDockMode,
		"kiri-dock-edge-delay": setDockEdgeDelay,
		"kiri-notch-mode": setNotchMode,
		"kiri-notch-edge-delay": setNotchEdgeDelay,
		"kiri-dock-enabled": setDockEnabled,
		"kiri-dock-icon-only": setDockIconOnly,
		"kiri-dock-separator-enabled": setDockSeparatorEnabled,
		"kiri-start-icon": setStartIcon,
		"kiri-dock-preview-enabled": setDockPreviewEnabled,
		"kiri-dock-show-background-apps": { set: setDockShowBackgroundApps, defaultValue: true },
		"kiri-dock-show-hidden-icons": { set: setDockShowHiddenIcons, defaultValue: false },
		"kiri-dock-adaptive": setDockAdaptive,
		"kiri-dock-win-number-enabled": setDockWinNumberEnabled,
		"kiri-start-menu-enabled": { set: setStartMenuEnabled, defaultValue: true },
		"kiri-dock-extras-position": setDockExtrasPosition,
		"kiri-dock-extras-drives": setDockExtrasDrives,
		"kiri-dock-extras-recycle-bin": setDockExtrasRecycleBin,
		"kiri-dock-task-view": setDockTaskView,
		"kiri-dock-extras-hidden-drives": setDockExtrasHiddenDrives,
		"kiri-dock-extras-folders": setDockExtrasFolders,
		"kiri-dock-extras-custom-folders": setDockExtrasCustomFolders,
		"kiri-weather-enabled": setWeatherEnabled,
		"kiri-calendar-enabled": setCalendarEnabled,
		"kiri-calendar-monday-first": setCalendarMondayFirst,
		"kiri-notch-command-center-enabled": setControlsPanelEnabled,
		"kiri-notch-devices-enabled": setDevicesPanelEnabled,
		"kiri-notch-system-enabled": setSystemPanelEnabled,
		"kiri-timer-sound-enabled": setTimerSoundEnabled,
		"kiri-music-mode-enabled": setMusicModeEnabled,
		"kiri-notch-remember-panel": setNotchRememberPanel,
		"kiri-notch-default-panel": (v: unknown) => setNotchDefaultPanel(asPanelChoice(v)),
		"kiri-music-compact-notch": setMusicCompactNotch,
		"kiri-media-ambience-enabled": setMediaAmbienceEnabled,
		"kiri-media-compact-glow-enabled": setMediaCompactGlowEnabled,
		"kiri-media-layout": setMediaLayout,
		"kiri-corners-enabled": setCornersEnabled,
		"kiri-edge-shine-enabled": setEdgeShineEnabled,
		"kiri-show-update-indicator": setShowUpdateIndicator,
		"kiri-time-format-24h": setTimeFormat24h,
		"kiri-low-battery-threshold": setLowBatteryThreshold,
		"kiri-scale": setScale,
		"kiri-temp-unit": (v) => setTempUnitFahrenheit(v === "fahrenheit"),
		"kiri-auto-update": setAutoUpdate,
		"kiri-volume-overlay-enabled": setVolumeOverlayEnabled,
		"kiri-volume-edge-enabled": setVolumeEdgeEnabled,
		"kiri-brightness-overlay-enabled": setBrightnessOverlayEnabled,
		"kiri-brightness-edge-enabled": setBrightnessEdgeEnabled,
		"kiri-theme-mode": setThemeMode,
		"kiri-theme-color": setThemeColor,
		"kiri-theme-opacity": setThemeOpacity,
		"kiri-theme-saturation": setThemeSaturation,
		"kiri-theme-brightness": setThemeBrightness,
		"kiri-weather-city": (v) => setCityName(v || ""),
		"kiri-language": {
			set: (v) => {
				const next = normalizeLanguageSetting(v);
				setLanguage(next);
				setLocale(resolveLanguage(next));
			},
			defaultValue: "system"
		}
	});

	// ── Listen for system accent changes (adaptive theme) ──
	useEffect(() => {
		const unlisten = listen<string>("system-accent-changed", (event) => {
			const mode = localStorage.getItem("kiri-theme-mode") || "dark";
			if (mode === "adaptive") {
				try {
					const hsl = hexToHsl(event.payload);
					setThemeSaturation(hsl.s / 100);
					setThemeBrightness(hsl.l / 100);
				} catch (e) {
					console.error("Failed to parse system accent color change HSL:", e);
				}
			}
		});
		return () => {
			unlisten.then((fn) => fn());
		};
	}, []);

	// ── City search debounce ──
	useEffect(() => {
		if (cityName.trim().length < 2) {
			setCitySearchResults([]);
			setShowCityDropdown(false);
			return;
		}

		const timeout = setTimeout(async () => {
			try {
				const res = await fetch(
					`https://geocoding-api.open-meteo.com/v1/search?name=${encodeURIComponent(cityName)}&count=5&language=${getLocale()}&format=json`
				);
				const data = await res.json();
				if (data.results && data.results.length > 0) {
					setCitySearchResults(
						data.results.map((r: any) => ({
							name: r.name,
							country: r.country || "",
							latitude: r.latitude,
							longitude: r.longitude
						}))
					);
					setShowCityDropdown(true);
				} else {
					setCitySearchResults([]);
				}
			} catch {
				setCitySearchResults([]);
			}
		}, 300);

		return () => clearTimeout(timeout);
	}, [cityName]);

	// ── Update checker ──
	const checkForUpdates = async (manual = true) => {
		setUpdateStatus("checking");
		try {
			const result = await invoke<UpdateCheckResult>("check_for_updates", { force: manual });
			if (result.available) {
				setUpdateStatus("available");
				setUpdateVersion(result.version ?? "");
			} else {
				setUpdateStatus("uptodate");
			}
		} catch (e) {
			console.error("Updater error:", e);
			setUpdateStatus("error");
		}
	};

	const installUpdate = async () => {
		try {
			setUpdateStatus("downloading");
			await invoke("install_update");
			setUpdateStatus("idle");
		} catch (e) {
			console.error(e);
			setUpdateStatus("error");
		}
	};

	// Reflect install progress triggered from any window (including auto-update).
	useEffect(() => {
		const unlisten = listen<{ status: string; progress?: number }>(
			"auto-update-status",
			(event) => {
				switch (event.payload.status) {
					case "downloading":
						setUpdateStatus("downloading");
						break;
					case "installing":
						setUpdateStatus("installing");
						break;
					case "done":
						setUpdateStatus((prev) =>
							prev === "downloading" || prev === "installing" ? "idle" : prev
						);
						break;
				}
			}
		);
		return () => {
			unlisten.then((fn) => fn());
		};
	}, []);

	// ── Autostart ──
	const toggleAutostart = async () => {
		try {
			const currentlyEnabled = await isEnabled();
			if (currentlyEnabled) {
				await disable();
				setAutostart(false);
			} else {
				await enable();
				setAutostart(true);
			}
		} catch (err) {}
	};

	// ── Simple boolean toggles ──
	const toggleWeather = () => {
		const next = !weatherEnabled;
		setWeatherEnabled(next);
		saveSetting("kiri-weather-enabled", String(next));
	};

	// The notch needs at least one panel, so the last one on can't be turned off.
	const enabledPanelCount =
		Number(calendarEnabled) +
		Number(controlsPanelEnabled) +
		Number(devicesPanelEnabled) +
		Number(systemPanelEnabled);

	const toggleCalendarMondayFirst = () => {
		const next = !calendarMondayFirst;
		setCalendarMondayFirst(next);
		saveSetting("kiri-calendar-monday-first", String(next));
	};

	const toggleCalendar = () => {
		const next = !calendarEnabled;
		if (!next && enabledPanelCount <= 1) return;
		setCalendarEnabled(next);
		saveSetting("kiri-calendar-enabled", String(next));
	};

	const toggleControlsPanel = () => {
		const next = !controlsPanelEnabled;
		if (!next && enabledPanelCount <= 1) return;
		setControlsPanelEnabled(next);
		saveSetting("kiri-notch-command-center-enabled", String(next));
	};

	const toggleDevicesPanel = () => {
		const next = !devicesPanelEnabled;
		if (!next && enabledPanelCount <= 1) return;
		setDevicesPanelEnabled(next);
		saveSetting("kiri-notch-devices-enabled", String(next));
	};

	const toggleSystemPanel = () => {
		const next = !systemPanelEnabled;
		if (!next && enabledPanelCount <= 1) return;
		setSystemPanelEnabled(next);
		saveSetting("kiri-notch-system-enabled", String(next));
	};

	const toggleTimerSound = () => {
		const next = !timerSoundEnabled;
		setTimerSoundEnabled(next);
		saveSetting("kiri-timer-sound-enabled", String(next));
	};

	const toggleMusicMode = () => {
		const next = !musicModeEnabled;
		setMusicModeEnabled(next);
		saveSetting("kiri-music-mode-enabled", String(next));
	};

	const toggleNotchRememberPanel = () => {
		const next = !notchRememberPanel;
		setNotchRememberPanel(next);
		saveSetting("kiri-notch-remember-panel", String(next));
	};

	const changeNotchDefaultPanel = (panel: NotchPanelChoice) => {
		setNotchDefaultPanel(panel);
		saveSetting("kiri-notch-default-panel", panel);
	};

	const toggleMusicCompactNotch = () => {
		const next = !musicCompactNotch;
		setMusicCompactNotch(next);
		saveSetting("kiri-music-compact-notch", String(next));
	};

	const toggleShelfPersist = () => {
		const next = !shelfPersist;
		setShelfPersist(next);
		saveSetting("kiri-shelf-persist", String(next));
	};

	const toggleMediaLayout = (layout: "classic" | "compact") => {
		setMediaLayout(layout);
		saveSetting("kiri-media-layout", layout);
	};

	const toggleVolumeOverlay = () => {
		const next = !volumeOverlayEnabled;
		setVolumeOverlayEnabled(next);
		saveSetting("kiri-volume-overlay-enabled", String(next));
	};

	const toggleVolumeEdge = () => {
		const next = !volumeEdgeEnabled;
		setVolumeEdgeEnabled(next);
		saveSetting("kiri-volume-edge-enabled", String(next));
	};

	const toggleBrightnessOverlay = () => {
		const next = !brightnessOverlayEnabled;
		setBrightnessOverlayEnabled(next);
		saveSetting("kiri-brightness-overlay-enabled", String(next));
	};

	const toggleBrightnessEdge = () => {
		const next = !brightnessEdgeEnabled;
		setBrightnessEdgeEnabled(next);
		saveSetting("kiri-brightness-edge-enabled", String(next));
	};

	const toggleAmbience = () => {
		const next = !mediaAmbienceEnabled;
		setMediaAmbienceEnabled(next);
		saveSetting("kiri-media-ambience-enabled", String(next));
	};

	const toggleCompactGlow = () => {
		const next = !mediaCompactGlowEnabled;
		setMediaCompactGlowEnabled(next);
		saveSetting("kiri-media-compact-glow-enabled", String(next));
	};

	const toggleEdgeShine = () => {
		const next = !edgeShineEnabled;
		setEdgeShineEnabled(next);
		saveSetting("kiri-edge-shine-enabled", String(next));
	};
	const toggleCorners = () => {
		const next = !cornersEnabled;
		setCornersEnabled(next);
		saveSetting("kiri-corners-enabled", String(next));
	};

	const toggleUpdateIndicator = () => {
		const next = !showUpdateIndicator;
		setShowUpdateIndicator(next);
		saveSetting("kiri-show-update-indicator", String(next));
	};

	const toggleTimeFormat24h = () => {
		const next = !timeFormat24h;
		setTimeFormat24h(next);
		saveSetting("kiri-time-format-24h", String(next));
	};

	const toggleTempUnit = () => {
		const next = !tempUnitFahrenheit;
		setTempUnitFahrenheit(next);
		saveSetting("kiri-temp-unit", next ? "fahrenheit" : "celsius");
	};

	const toggleDock = () => {
		const next = !dockEnabled;
		setDockEnabled(next);
		saveSetting("kiri-dock-enabled", String(next));
	};

	const toggleDockPreview = () => {
		const next = !dockPreviewEnabled;
		setDockPreviewEnabled(next);
		saveSetting("kiri-dock-preview-enabled", String(next));
	};

	const toggleDockShowHiddenIcons = () => {
		const next = !dockShowHiddenIcons;
		setDockShowHiddenIcons(next);
		saveSetting("kiri-dock-show-hidden-icons", String(next));
	};

	const toggleDockShowBackgroundApps = () => {
		const next = !dockShowBackgroundApps;
		setDockShowBackgroundApps(next);
		saveSetting("kiri-dock-show-background-apps", String(next));
	};

	const toggleDockIconOnly = () => {
		const next = !dockIconOnly;
		setDockIconOnly(next);
		saveSetting("kiri-dock-icon-only", String(next));
	};

	const toggleDockSeparator = () => {
		const next = !dockSeparatorEnabled;
		setDockSeparatorEnabled(next);
		saveSetting("kiri-dock-separator-enabled", String(next));
	};

	const handleStartIconChange = (icon: string) => {
		setStartIcon(icon);
		saveSetting("kiri-start-icon", icon);
	};

	const toggleDockAdaptive = () => {
		const next = !dockAdaptive;
		setDockAdaptive(next);
		saveSetting("kiri-dock-adaptive", String(next));
	};

	const toggleDockWinNumber = () => {
		const next = !dockWinNumberEnabled;
		setDockWinNumberEnabled(next);
		saveSetting("kiri-dock-win-number-enabled", String(next));
	};

	const toggleStartMenu = () => {
		const next = !startMenuEnabled;
		setStartMenuEnabled(next);
		saveSetting("kiri-start-menu-enabled", String(next));
	};

	const handleDockExtrasPositionChange = (position: string) => {
		setDockExtrasPosition(position);
		saveSetting("kiri-dock-extras-position", position);
	};

	const toggleDockExtrasDrives = () => {
		const next = !dockExtrasDrives;
		setDockExtrasDrives(next);
		saveSetting("kiri-dock-extras-drives", String(next));
	};

	const toggleDockExtrasDrive = (letter: string) => {
		const next = toggleHiddenDrive(dockExtrasHiddenDrives, letter);
		setDockExtrasHiddenDrives(next);
		saveSetting("kiri-dock-extras-hidden-drives", next);
	};

	const toggleDockExtrasRecycleBin = () => {
		const next = !dockExtrasRecycleBin;
		setDockExtrasRecycleBin(next);
		saveSetting("kiri-dock-extras-recycle-bin", String(next));
	};

	const toggleDockTaskView = () => {
		const next = !dockTaskView;
		setDockTaskView(next);
		saveSetting("kiri-dock-task-view", String(next));
	};

	const toggleDockExtraFolder = (id: string) => {
		const next = toggleEnabledFolder(dockExtrasFolders, id);
		setDockExtrasFolders(next);
		saveSetting("kiri-dock-extras-folders", next);
	};

	const handleAddDockExtraFolder = async () => {
		try {
			const { open: openDialog } = await import("@tauri-apps/plugin-dialog");
			const selected = await openDialog({
				title: t("ui.useSettings.addAFolderToTheDock"),
				directory: true,
				multiple: false
			});
			if (typeof selected === "string") {
				const next = addCustomFolder(dockExtrasCustomFolders, selected);
				setDockExtrasCustomFolders(next);
				saveSetting("kiri-dock-extras-custom-folders", next);
			}
		} catch (e) {
			console.error("Folder picker failed:", e);
		}
	};

	const handleRemoveDockExtraFolder = (path: string) => {
		const next = removeCustomFolder(dockExtrasCustomFolders, path);
		setDockExtrasCustomFolders(next);
		saveSetting("kiri-dock-extras-custom-folders", next);
	};

	const toggleAutoUpdate = () => {
		const next = !autoUpdate;
		setAutoUpdate(next);
		saveSetting("kiri-auto-update", String(next));
	};

	const handleLanguageChange = (code: string) => {
		const next = normalizeLanguageSetting(code);
		setLanguage(next);
		setLocale(resolveLanguage(next));
		saveSetting("kiri-language", next);
	};

	// ── Value setters ──
	const setDockModeValue = (newMode: string) => {
		setDockMode(newMode);
		saveSetting("kiri-dock-mode", newMode);
	};

	const setNotchModeValue = (newMode: string) => {
		setNotchMode(newMode);
		saveSetting("kiri-notch-mode", newMode);
	};

	const handleDockEdgeDelayChange = (val: number) => {
		setDockEdgeDelay(val);
		saveSetting("kiri-dock-edge-delay", val.toString());
	};

	const handleNotchEdgeDelayChange = (val: number) => {
		setNotchEdgeDelay(val);
		saveSetting("kiri-notch-edge-delay", val.toString());
	};

	const handleThresholdChange = (val: number) => {
		setLowBatteryThreshold(val);
		saveSetting("kiri-low-battery-threshold", val.toString());
	};

	const handleScaleChange = (val: number) => {
		setScale(val);
		saveSetting("kiri-scale", val.toString());
	};

	const handleWidgetsChange = (config: WidgetConfig) => {
		setStatusWidgets(config);
		saveSetting("kiri-status-widgets", JSON.stringify(config));
	};

	// ── Theme handlers ──
	const handleThemeModeChange = async (mode: string) => {
		setThemeMode(mode);
		saveSetting("kiri-theme-mode", mode);

		if (mode === "adaptive") {
			try {
				const accentHex = await invoke<string>("get_system_accent_color");
				const hsl = hexToHsl(accentHex);
				setThemeSaturation(hsl.s / 100);
				saveSetting("kiri-theme-saturation", String(hsl.s / 100));
				setThemeBrightness(hsl.l / 100);
				saveSetting("kiri-theme-brightness", String(hsl.l / 100));
			} catch (e) {
				console.error("Failed to parse adaptive accent HSL:", e);
			}
		}
	};

	const handleThemeColorChange = (color: string) => {
		setThemeColor(color);
		saveSetting("kiri-theme-color", color);

		try {
			const hsl = hexToHsl(color);
			setThemeSaturation(hsl.s / 100);
			saveSetting("kiri-theme-saturation", String(hsl.s / 100));
			setThemeBrightness(hsl.l / 100);
			saveSetting("kiri-theme-brightness", String(hsl.l / 100));
		} catch (e) {
			console.error("Failed to parse custom color HSL:", e);
		}
	};

	const handleOpacityChange = (value: number) => {
		setThemeOpacity(value);
		saveSetting("kiri-theme-opacity", String(value));
	};

	const handleSaturationChange = (value: number) => {
		setThemeSaturation(value);
		saveSetting("kiri-theme-saturation", String(value));
	};

	const handleBrightnessChange = (value: number) => {
		setThemeBrightness(value);
		saveSetting("kiri-theme-brightness", String(value));
	};

	// ── City search ──
	const selectCity = async (city: {
		name: string;
		country: string;
		latitude: number;
		longitude: number;
	}) => {
		setCityName(city.name);
		setShowCityDropdown(false);
		setCitySearchResults([]);
		const saved =
			(await saveLocation("kiri-weather-lat", city.latitude.toString())) &&
			(await saveLocation("kiri-weather-lon", city.longitude.toString())) &&
			(await saveSetting("kiri-weather-city", city.name));
		if (saved) emit("weather-refresh", { lat: city.latitude, lon: city.longitude });
	};

	const handleCityClear = async () => {
		setCityName("");
		setShowCityDropdown(false);
		setCitySearchResults([]);
		const saved =
			(await saveLocation("kiri-weather-lat", null)) &&
			(await saveLocation("kiri-weather-lon", null)) &&
			(await saveSetting("kiri-weather-city", null));
		if (saved) emit("weather-refresh", true);
	};

	// ── Reset to defaults ──
	const resetToDefaults = async () => {
		try {
			const { ask } = await import("@tauri-apps/plugin-dialog");
			const confirmed = await ask(t("settings.dialogs.resetBody"), {
				title: t("settings.dialogs.resetTitle"),
				kind: "warning",
				okLabel: t("settings.dialogs.resetConfirm"),
				cancelLabel: t("common.cancel")
			});
			if (!confirmed) return;

			await invoke("reset_settings");

			// settings.json is cleared, but every window also caches kiri keys
			// in localStorage; drop them so the restart can't resurrect values.
			// The first-run/version sentinels are lifecycle markers, not
			// preferences — keeping them avoids replaying the splash, which
			// would also re-trigger the first-run autostart enable.
			const keep = new Set(["kiri-first-run", "kiri-app-version"]);
			for (const key of Object.keys(localStorage)) {
				if (key.startsWith("kiri-") && !keep.has(key)) localStorage.removeItem(key);
			}

			await invoke("restart_kiri").catch(console.error);
		} catch (e) {
			console.error("Reset failed:", e);
		}
	};

	// ── Export / Import ──
	// The backend opens the native dialog and owns the file path, so these
	// cannot be used to read or write arbitrary files from a webview.
	const handleExportSettings = async () => {
		setExportStatus("exporting");
		try {
			const filePath = await invoke<string | null>("export_settings_to_file", {
				title: t("settings.dialogs.exportTitle")
			});
			if (filePath) {
				setExportStatus("success");
				setTimeout(() => setExportStatus("idle"), 2000);
			} else {
				setExportStatus("idle");
			}
		} catch (e) {
			console.error("Export failed:", e);
			setExportStatus("error");
			setTimeout(() => setExportStatus("idle"), 3000);
		}
	};

	const handleImportSettings = async () => {
		setImportStatus("importing");
		try {
			const filePath = await invoke<string | null>("import_settings_from_file", {
				title: t("settings.dialogs.importTitle")
			});
			if (filePath) {
				await loadAllSettings();
				setImportStatus("success");
				setTimeout(() => setImportStatus("idle"), 2000);
			} else {
				setImportStatus("idle");
			}
		} catch (e) {
			console.error("Import failed:", e);
			setImportStatus("error");
			setTimeout(() => setImportStatus("idle"), 3000);
		}
	};

	return {
		followCursorMonitor,
		toggleFollowCursorMonitor,
		hardware,
		setModuleMode,
		agentAlertsEnabled,
		toggleAgentAlerts: () => { void saveSetting("kiri-agent-alerts-enabled", String(!agentAlertsEnabled)); },
		isLoaded,
		flushPendingSaves,
		saveError,
		saveErrorDetail,
		dismissSaveError,
		// System
		autostart,
		toggleAutostart,
		language,
		handleLanguageChange,
		autoUpdate,
		toggleAutoUpdate,
		lowBatteryThreshold,
		handleThresholdChange,
		timeFormat24h,
		toggleTimeFormat24h,
		showUpdateIndicator,
		toggleUpdateIndicator,
		scale,
		handleScaleChange,
		cornersEnabled,
		toggleCorners,
		edgeShineEnabled,
		toggleEdgeShine,

		// Theme
		themeMode,
		handleThemeModeChange,
		themeColor,
		handleThemeColorChange,
		themeOpacity,
		handleOpacityChange,
		themeSaturation,
		handleSaturationChange,
		themeBrightness,
		handleBrightnessChange,

		// Notch
		notchMode,
		setNotchModeValue,
		notchEdgeDelay,
		handleNotchEdgeDelayChange,
		calendarMondayFirst,
		toggleCalendarMondayFirst,
		calendarEnabled,
		toggleCalendar,
		controlsPanelEnabled,
		toggleControlsPanel,
		devicesPanelEnabled,
		toggleDevicesPanel,
		systemPanelEnabled,
		toggleSystemPanel,
		enabledPanelCount,
		timerSoundEnabled,
		toggleTimerSound,
		musicModeEnabled,
		toggleMusicMode,
		notchRememberPanel,
		toggleNotchRememberPanel,
		notchDefaultPanel,
		changeNotchDefaultPanel,
		musicCompactNotch,
		toggleMusicCompactNotch,
		shelfPersist,
		toggleShelfPersist,
		mediaLayout,
		toggleMediaLayout,
		mediaAmbienceEnabled,
		toggleAmbience,
		mediaCompactGlowEnabled,
		toggleCompactGlow,

		// Weather
		weatherEnabled,
		toggleWeather,
		tempUnitFahrenheit,
		toggleTempUnit,
		cityName,
		setCityName,
		citySearchResults,
		showCityDropdown,
		setShowCityDropdown,
		selectCity,
		handleCityClear,

		// Widgets
		statusWidgets,
		handleWidgetsChange,

		// Dock
		dockEnabled,
		toggleDock,
		dockMode,
		setDockModeValue,
		dockEdgeDelay,
		handleDockEdgeDelayChange,
		dockPreviewEnabled,
		toggleDockPreview,
		dockShowBackgroundApps,
		dockShowHiddenIcons,
		toggleDockShowHiddenIcons,
		toggleDockShowBackgroundApps,
		dockIconOnly,
		toggleDockIconOnly,
		dockSeparatorEnabled,
		toggleDockSeparator,
		startIcon,
		handleStartIconChange,
		dockAdaptive,
		toggleDockAdaptive,
		dockWinNumberEnabled,
		toggleDockWinNumber,
		startMenuEnabled,
		toggleStartMenu,
		dockExtrasPosition,
		handleDockExtrasPositionChange,
		dockExtrasDrives,
		toggleDockExtrasDrives,
		dockExtrasHiddenDrives,
		toggleDockExtrasDrive,
		dockExtrasRecycleBin,
		toggleDockExtrasRecycleBin,
		dockTaskView,
		toggleDockTaskView,
		dockExtrasFolders,
		toggleDockExtraFolder,
		dockExtrasCustomFolders,
		handleAddDockExtraFolder,
		handleRemoveDockExtraFolder,

		// Overlays
		volumeOverlayEnabled,
		toggleVolumeOverlay,
		volumeEdgeEnabled,
		toggleVolumeEdge,
		brightnessOverlayEnabled,
		toggleBrightnessOverlay,
		brightnessEdgeEnabled,
		toggleBrightnessEdge,

		// Updates
		updateStatus,
		updateVersion,
		appVersion,
		checkForUpdates,
		installUpdate,

		// Import / Export
		exportStatus,
		importStatus,
		handleExportSettings,
		handleImportSettings,

		// Utilities
		restartKiri: () => invoke("restart_kiri"),
		resetToDefaults,
		quitKiri: () => invoke("quit_kiri")
	};
}
