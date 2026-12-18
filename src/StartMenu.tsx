import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { motion } from "framer-motion";
import { Lock, LogOut, Moon, Power, RotateCcw, Search } from "lucide-react";
import { t, useTranslation, resolveLanguage, setLocale } from "./i18n";
import { initTheme } from "./theme";
import { useSettingsSync } from "./hooks/useSettingsSync";
import type { AppInfo } from "./dockApps";

const COLUMNS = 6;
const PINNED_KEY = "bloom-start-pinned";

type Tab = "pinned" | "all";
type PowerAction = "lock" | "sleep" | "sign-out" | "restart" | "shutdown";
interface Pin {
	name: string;
	path: string;
}

const POWER_ACTIONS: { action: PowerAction; icon: typeof Power; label: () => string }[] = [
	{ action: "lock", icon: Lock, label: () => t("startMenu.lock") },
	{ action: "sleep", icon: Moon, label: () => t("startMenu.sleep") },
	{ action: "sign-out", icon: LogOut, label: () => t("startMenu.signOut") },
	{ action: "restart", icon: RotateCcw, label: () => t("startMenu.restart") },
	{ action: "shutdown", icon: Power, label: () => t("startMenu.shutdown") }
];

const samePin = (a: Pin, b: Pin) =>
	a.path.toLowerCase() === b.path.toLowerCase() && a.name === b.name;

function parsePins(value: unknown): Pin[] | null {
	if (typeof value !== "string") return null;
	try {
		const list = JSON.parse(value);
		if (!Array.isArray(list)) return null;
		return list
			.filter((p) => p && typeof p.name === "string" && typeof p.path === "string")
			.map((p) => ({ name: p.name, path: p.path }));
	} catch {
		return null;
	}
}

// Icons survive between opens: the window is hidden, never destroyed.
const iconCache = new Map<string, string | null>();
const iconRequests = new Map<string, Promise<string | null>>();

function loadIcon(path: string): Promise<string | null> {
	if (iconCache.has(path)) return Promise.resolve(iconCache.get(path) ?? null);
	let request = iconRequests.get(path);
	if (!request) {
		request = invoke<string | null>("get_app_icon", { path })
			.catch(() => null)
			.then((icon) => {
				iconCache.set(path, icon);
				iconRequests.delete(path);
				return icon;
			});
		iconRequests.set(path, request);
	}
	return request;
}

/** Every word of the query appears somewhere in the name. */
function matchesQuery(name: string, query: string): boolean {
	const lower = name.toLowerCase();
	return query
		.toLowerCase()
		.split(/\s+/)
		.filter(Boolean)
		.every((part) => lower.includes(part));
}

function rank(name: string, query: string): number {
	const lower = name.toLowerCase();
	const q = query.trim().toLowerCase();
	if (lower === q) return 0;
	if (lower.startsWith(q)) return 1;
	if (lower.split(/[\s\-_.()]+/).some((w) => w.startsWith(q))) return 2;
	return 3;
}

function AppTile({
	app,
	selected,
	onLaunch,
	onHover,
	onMenu,
	root
}: {
	app: Pin;
	selected: boolean;
	onLaunch: (app: Pin) => void;
	onHover: () => void;
	onMenu: (app: Pin, x: number, y: number) => void;
	root: HTMLElement | null;
}) {
	const ref = useRef<HTMLButtonElement>(null);
	const [icon, setIcon] = useState<string | null>(() => iconCache.get(app.path) ?? null);

	useEffect(() => {
		if (iconCache.has(app.path)) {
			setIcon(iconCache.get(app.path) ?? null);
			return;
		}
		const node = ref.current;
		if (!node) return;
		let active = true;
		const observer = new IntersectionObserver(
			(entries) => {
				if (!entries.some((e) => e.isIntersecting)) return;
				observer.disconnect();
				loadIcon(app.path).then((value) => active && setIcon(value));
			},
			{ root, rootMargin: "120px" }
		);
		observer.observe(node);
		return () => {
			active = false;
			observer.disconnect();
		};
	}, [app.path, root]);

	useEffect(() => {
		if (selected) ref.current?.scrollIntoView({ block: "nearest" });
	}, [selected]);

	return (
		<button
			ref={ref}
			type="button"
			className={`start-tile${selected ? " selected" : ""}`}
			onClick={() => onLaunch(app)}
			onContextMenu={(e) => {
				e.preventDefault();
				onMenu(app, e.clientX, e.clientY);
			}}
			onMouseMove={onHover}
			title={app.name}
			tabIndex={-1}
		>
			<span className="start-tile-icon">
				{icon ? (
					<img src={icon} alt="" draggable={false} />
				) : (
					<span className="start-tile-initial">{app.name.charAt(0).toUpperCase()}</span>
				)}
			</span>
			<span className="start-tile-name">{app.name}</span>
		</button>
	);
}

export default function StartMenu() {
	const { locale } = useTranslation();
	const [apps, setApps] = useState<AppInfo[]>([]);
	const [loading, setLoading] = useState(true);
	const [pins, setPins] = useState<Pin[]>(() => parsePins(localStorage.getItem(PINNED_KEY)) ?? []);
	const [tab, setTab] = useState<Tab>("pinned");
	const [query, setQuery] = useState("");
	const [selected, setSelected] = useState(0);
	const [openCount, setOpenCount] = useState(0);
	const [powerOpen, setPowerOpen] = useState(false);
	const [menu, setMenu] = useState<{ app: Pin; x: number; y: number } | null>(null);
	const [grid, setGrid] = useState<HTMLDivElement | null>(null);
	const inputRef = useRef<HTMLInputElement>(null);

	useEffect(() => initTheme(), []);

	// Settings are authoritative. Without saved pins, start from the dock's.
	useEffect(() => {
		invoke<Record<string, unknown>>("load_settings")
			.then(async (settings) => {
				const language = settings?.["bloom-language"];
				setLocale(resolveLanguage(language == null ? null : String(language)));
				const saved = parsePins(settings?.[PINNED_KEY]);
				if (saved) {
					setPins(saved);
					return;
				}
				const dock = await invoke<AppInfo[]>("load_pinned_apps").catch(() => []);
				setPins(
					dock
						.filter((app) => app.path && app.path !== "start" && app.path !== "bloom-settings")
						.map((app) => ({ name: app.name, path: app.path }))
				);
			})
			.catch(() => {});
	}, []);

	useSettingsSync({
		"bloom-language": {
			set: (value) => setLocale(resolveLanguage(value == null ? null : String(value))),
			defaultValue: null
		}
	});

	const savePins = useCallback((next: Pin[]) => {
		setPins(next);
		const value = JSON.stringify(next);
		invoke("save_setting", { key: PINNED_KEY, value })
			.then(() => localStorage.setItem(PINNED_KEY, value))
			.catch((error) => console.error("Failed to save Start pins:", error));
	}, []);

	const loadApps = useCallback(async () => {
		try {
			const list = await invoke<AppInfo[]>("get_installed_apps");
			const seen = new Set<string>();
			const unique = list.filter((app) => {
				const key = app.name.toLowerCase();
				if (seen.has(key)) return false;
				seen.add(key);
				return true;
			});
			setApps(unique.sort((a, b) => a.name.localeCompare(b.name, locale)));
		} catch (error) {
			console.error("Failed to load apps:", error);
		} finally {
			setLoading(false);
		}
	}, [locale]);

	useEffect(() => {
		void loadApps();
		const updated = listen("installed-apps-updated", () => void loadApps());
		return () => {
			updated.then((f) => f());
		};
	}, [loadApps]);

	const close = useCallback((blurred = false) => {
		setPowerOpen(false);
		setMenu(null);
		invoke("hide_start_menu", { blurred }).catch(() => {});
	}, []);

	useEffect(() => {
		const opened = listen("start-menu-opened", () => {
			setQuery("");
			setTab("pinned");
			setSelected(0);
			setPowerOpen(false);
			setMenu(null);
			setOpenCount((n) => n + 1);
			grid?.scrollTo({ top: 0 });
			requestAnimationFrame(() => inputRef.current?.focus());
			// Apps installed since the last open show up on the next update.
			invoke("refresh_installed_apps").catch(() => {});
		});
		const onBlur = () => close(true);
		window.addEventListener("blur", onBlur);
		return () => {
			opened.then((f) => f());
			window.removeEventListener("blur", onBlur);
		};
	}, [close, grid]);

	const searching = query.trim() !== "";
	const results: Pin[] = useMemo(() => {
		const q = query.trim();
		if (q) {
			return apps
				.filter((app) => matchesQuery(app.name, q))
				.sort((a, b) => rank(a.name, q) - rank(b.name, q));
		}
		return tab === "pinned" ? pins : apps;
	}, [apps, pins, query, tab]);

	useEffect(() => {
		setSelected(0);
		grid?.scrollTo({ top: 0 });
	}, [query, tab, grid]);

	const launch = useCallback(
		(app: Pin) => {
			invoke("open_app", { appName: app.path }).catch((error) =>
				console.error(`Failed to open ${app.name}:`, error)
			);
			close();
		},
		[close]
	);

	const runPower = (action: PowerAction) => {
		setPowerOpen(false);
		invoke("start_menu_power", { action }).catch((error) =>
			console.error(`Power action ${action} failed:`, error)
		);
	};

	const pinIndex = menu ? pins.findIndex((p) => samePin(p, menu.app)) : -1;
	const movePin = (delta: number) => {
		const target = pinIndex + delta;
		if (pinIndex < 0 || target < 0 || target >= pins.length) return;
		const next = [...pins];
		[next[pinIndex], next[target]] = [next[target], next[pinIndex]];
		savePins(next);
	};

	const onKeyDown = (e: React.KeyboardEvent) => {
		if (e.key === "Escape") {
			e.preventDefault();
			if (menu) setMenu(null);
			else if (powerOpen) setPowerOpen(false);
			else if (query) setQuery("");
			else close();
			return;
		}
		if (e.key === "Tab" && !searching) {
			e.preventDefault();
			setTab((current) => (current === "pinned" ? "all" : "pinned"));
			return;
		}
		const last = results.length - 1;
		const move = (delta: number) => {
			e.preventDefault();
			setSelected((i) => Math.max(0, Math.min(last, i + delta)));
		};
		if (e.key === "ArrowRight") move(1);
		else if (e.key === "ArrowLeft") move(-1);
		else if (e.key === "ArrowDown") move(COLUMNS);
		else if (e.key === "ArrowUp") move(-COLUMNS);
		else if (e.key === "Enter") {
			e.preventDefault();
			const target = results[selected];
			if (target) launch(target);
		}
	};

	return (
		<div
			className="start-root"
			onMouseDown={(e) => {
				if (e.target === e.currentTarget) close();
				else if (menu && !(e.target as HTMLElement).closest(".start-context-menu")) setMenu(null);
			}}
			onKeyDown={onKeyDown}
		>
			<motion.div
				key={openCount}
				className="start-panel"
				initial={{ opacity: 0, y: 14, scale: 0.97 }}
				animate={{ opacity: 1, y: 0, scale: 1 }}
				transition={{ type: "spring", stiffness: 520, damping: 38, mass: 0.7 }}
			>
				<div className="start-header">
					<div className="start-search">
						<Search size={15} strokeWidth={2} className="start-search-icon" />
						<input
							ref={inputRef}
							value={query}
							onChange={(e) => setQuery(e.target.value)}
							placeholder={t("startMenu.searchPlaceholder")}
							aria-label={t("startMenu.searchPlaceholder")}
							spellCheck={false}
							autoFocus
						/>
					</div>
					<div className="start-power-wrap">
						<button
							type="button"
							className={`start-round-btn${powerOpen ? " active" : ""}`}
							onClick={() => setPowerOpen((open) => !open)}
							title={t("startMenu.power")}
							aria-label={t("startMenu.power")}
							aria-expanded={powerOpen}
						>
							<Power size={16} strokeWidth={1.9} />
						</button>
						{powerOpen && (
							<motion.div
								className="start-power-menu"
								role="menu"
								initial={{ opacity: 0, y: -6, scale: 0.97 }}
								animate={{ opacity: 1, y: 0, scale: 1 }}
								transition={{ duration: 0.14 }}
							>
								{POWER_ACTIONS.map(({ action, icon: Icon, label }) => (
									<button
										key={action}
										type="button"
										role="menuitem"
										className="start-menu-item"
										onClick={() => runPower(action)}
									>
										<Icon size={15} strokeWidth={1.9} />
										<span>{label()}</span>
									</button>
								))}
							</motion.div>
						)}
					</div>
				</div>

				{!searching && (
					<div className="start-tabs" role="tablist">
						<button
							type="button"
							role="tab"
							aria-selected={tab === "pinned"}
							className={`start-tab${tab === "pinned" ? " active" : ""}`}
							onClick={() => setTab("pinned")}
						>
							{t("startMenu.pinned")}
						</button>
						<button
							type="button"
							role="tab"
							aria-selected={tab === "all"}
							className={`start-tab${tab === "all" ? " active" : ""}`}
							onClick={() => setTab("all")}
						>
							{t("startMenu.allApps")}
						</button>
					</div>
				)}

				<div className="start-grid-scroll" ref={setGrid}>
					{results.length > 0 ? (
						<div className="start-grid">
							{results.map((app, index) => (
								<AppTile
									key={`${app.path}|${app.name}`}
									app={app}
									selected={index === selected}
									onLaunch={launch}
									onHover={() => index !== selected && setSelected(index)}
									onMenu={(target, x, y) => setMenu({ app: target, x, y })}
									root={grid}
								/>
							))}
						</div>
					) : (
						<div className="start-empty">
							{searching
								? t("startMenu.noResults", { query: query.trim() })
								: tab === "pinned"
									? t("startMenu.pinnedEmpty")
									: loading
										? t("startMenu.loading")
										: t("startMenu.noApps")}
						</div>
					)}
				</div>
			</motion.div>
			{menu && (
				<div
					className="start-context-menu"
					role="menu"
					style={{
						left: Math.min(menu.x, window.innerWidth - 190),
						top: Math.min(menu.y, window.innerHeight - 150)
					}}
				>
					{pinIndex < 0 ? (
						<button
							type="button"
							role="menuitem"
							className="start-menu-item"
							onClick={() => {
								savePins([...pins, menu.app]);
								setMenu(null);
							}}
						>
							{t("startMenu.pin")}
						</button>
					) : (
						<>
							{!searching && tab === "pinned" && pinIndex > 0 && (
								<button
									type="button"
									role="menuitem"
									className="start-menu-item"
									onClick={() => {
										movePin(-1);
										setMenu(null);
									}}
								>
									{t("startMenu.moveLeft")}
								</button>
							)}
							{!searching && tab === "pinned" && pinIndex < pins.length - 1 && (
								<button
									type="button"
									role="menuitem"
									className="start-menu-item"
									onClick={() => {
										movePin(1);
										setMenu(null);
									}}
								>
									{t("startMenu.moveRight")}
								</button>
							)}
							<button
								type="button"
								role="menuitem"
								className="start-menu-item"
								onClick={() => {
									savePins(pins.filter((_, i) => i !== pinIndex));
									setMenu(null);
								}}
							>
								{t("startMenu.unpin")}
							</button>
						</>
					)}
				</div>
			)}
		</div>
	);
}
