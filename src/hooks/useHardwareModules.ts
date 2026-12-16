import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useSettingsSync } from "./useSettingsSync";

/**
 * Laptop-only features are grouped into modules that can be switched off on a
 * desktop. Each is stored as `"auto"` (follow the hardware, the default),
 * `"true"` (force on) or `"false"` (off everywhere).
 */
export type ModuleMode = "auto" | "true" | "false";

export const MODULE_KEYS = {
	battery: "bloom-module-battery",
	brightness: "bloom-module-brightness"
} as const;

export type HardwareModule = keyof typeof MODULE_KEYS;

export interface HardwareCaps {
	battery: boolean;
	brightness: boolean;
}

export function asModuleMode(value: unknown): ModuleMode {
	const v = String(value);
	return v === "true" || v === "false" ? v : "auto";
}

function readMode(module: HardwareModule): ModuleMode {
	return asModuleMode(localStorage.getItem(MODULE_KEYS[module]));
}

export function resolveModule(mode: ModuleMode, detected: boolean): boolean {
	return mode === "auto" ? detected : mode === "true";
}

// Hardware does not change while Bloom runs; ask the backend once per window.
let capsPromise: Promise<HardwareCaps> | null = null;
export function loadHardwareCaps(): Promise<HardwareCaps> {
	capsPromise ??= invoke<HardwareCaps>("get_hardware_caps").catch(() => ({
		battery: false,
		brightness: false
	}));
	return capsPromise;
}

/** Whether each hardware module is active in this window, kept in sync with settings. */
export function useHardwareModules() {
	const [batteryMode, setBatteryMode] = useState<ModuleMode>(() => readMode("battery"));
	const [brightnessMode, setBrightnessMode] = useState<ModuleMode>(() => readMode("brightness"));
	const [caps, setCaps] = useState<HardwareCaps | null>(null);

	useEffect(() => {
		let alive = true;
		// The brightness watcher detects the panel shortly after launch, so
		// re-ask once in case the first answer came before it finished.
		loadHardwareCaps().then((c) => alive && setCaps(c));
		const retry = setTimeout(() => {
			invoke<HardwareCaps>("get_hardware_caps")
				.then((c) => alive && setCaps(c))
				.catch(() => {});
		}, 3000);
		return () => {
			alive = false;
			clearTimeout(retry);
		};
	}, []);

	useSettingsSync({
		[MODULE_KEYS.battery]: { set: (v) => setBatteryMode(asModuleMode(v)), defaultValue: "auto" },
		[MODULE_KEYS.brightness]: {
			set: (v) => setBrightnessMode(asModuleMode(v)),
			defaultValue: "auto"
		}
	});

	const detected = caps ?? { battery: false, brightness: false };
	return {
		caps,
		batteryMode,
		brightnessMode,
		battery: resolveModule(batteryMode, detected.battery),
		brightness: resolveModule(brightnessMode, detected.brightness)
	};
}
