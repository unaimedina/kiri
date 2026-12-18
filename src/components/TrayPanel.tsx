import { t, useTranslation } from "../i18n";
import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ChevronLeft, LoaderCircle, RefreshCw } from "lucide-react";
import "./QuickPanel.css";

interface TrayApp {
	name: string;
	path: string;
	tray_ids: string[];
	tray_names: string[];
	window_handles: number[];
}

interface TrayEntry {
	id: string;
	path: string;
	name: string;
}

interface TrayPanelProps {
	onBack: () => void;
	/** Keeps the notch open while an app's native tray menu is showing. */
	onPinChange: (pinned: boolean) => void;
}

// Bloom hides the native taskbar, so its tray overflow can't be relied on.
// This lists the same live notification icons the dock reads and drives them
// through the backend's UI Automation path: click activates, right-click
// opens the app's own menu at the pointer.
export function TrayPanel({ onBack, onPinChange }: TrayPanelProps) {
	useTranslation();
	const [entries, setEntries] = useState<TrayEntry[] | null>(null);
	const [icons, setIcons] = useState<Record<string, string>>({});
	const [loading, setLoading] = useState(false);
	const [busy, setBusy] = useState<string | null>(null);
	const [error, setError] = useState(false);
	const pendingIcons = useRef(new Set<string>());
	const loadSeq = useRef(0);

	const load = useCallback(async () => {
		const seq = ++loadSeq.current;
		setLoading(true);
		try {
			const apps = await invoke<TrayApp[]>("get_tray_apps");
			if (seq !== loadSeq.current) return;
			const next = apps.flatMap((app) =>
				app.tray_ids.map((id, index) => ({
					id,
					path: app.path,
					name: app.tray_names[index]?.trim() || app.name
				}))
			);
			setEntries((prev) => (JSON.stringify(prev) === JSON.stringify(next) ? prev : next));
		} catch (e) {
			console.error("[tray] list failed:", e);
			if (seq === loadSeq.current) setEntries((prev) => prev ?? []);
		} finally {
			if (seq === loadSeq.current) setLoading(false);
		}
	}, []);

	// Icons come and go as apps start and quit; keep the list converging
	// while the panel is open.
	useEffect(() => {
		void load();
		const interval = window.setInterval(() => void load(), 3000);
		return () => {
			window.clearInterval(interval);
			loadSeq.current += 1;
			onPinChange(false);
		};
	}, [load, onPinChange]);

	useEffect(() => {
		for (const entry of entries ?? []) {
			const key = entry.path;
			if (icons[key] || pendingIcons.current.has(key)) continue;
			pendingIcons.current.add(key);
			invoke<string | null>("get_app_icon", { path: key, name: null, hwnd: null })
				.then((icon) => {
					if (icon) setIcons((prev) => ({ ...prev, [key]: icon }));
				})
				.catch((e) => console.error(`[tray] icon failed for ${key}:`, e))
				.finally(() => pendingIcons.current.delete(key));
		}
	}, [entries, icons]);

	const activate = async (entry: TrayEntry) => {
		if (busy) return;
		setBusy(entry.id);
		setError(false);
		try {
			await invoke("activate_tray_icon", { trayId: entry.id });
		} catch (e) {
			console.error("[tray] activate failed:", e);
			setError(true);
			void load();
		} finally {
			setBusy(null);
		}
	};

	const openMenu = async (e: React.MouseEvent, entry: TrayEntry) => {
		e.preventDefault();
		e.stopPropagation();
		if (busy) return;
		setBusy(entry.id);
		setError(false);
		// The command returns once the app's menu closes; keep the notch open
		// meanwhile so the pointer moving onto the menu doesn't collapse it.
		onPinChange(true);
		try {
			await invoke("show_tray_context_menu", { trayId: entry.id });
		} catch (e) {
			console.error("[tray] menu failed:", e);
			setError(true);
			void load();
		} finally {
			setBusy(null);
			onPinChange(false);
		}
	};

	const renderBody = () => {
		if (entries === null) {
			return (
				<div className="qp-empty">
					<LoaderCircle className="qp-spin" />
				</div>
			);
		}
		if (entries.length === 0) {
			return <div className="qp-empty">{t("ui.trayPanel.empty")}</div>;
		}
		return (
			<ul className="qp-list tp-grid">
				{entries.map((entry) => (
					<li key={entry.id}>
						<button
							className={`tp-tile ${busy === entry.id ? "busy" : ""}`}
							onClick={() => void activate(entry)}
							onContextMenu={(e) => void openMenu(e, entry)}
							title={t("ui.trayPanel.iconHint", { name: entry.name })}
							aria-label={entry.name}
							disabled={busy !== null && busy !== entry.id}
						>
							<span className="tp-icon">
								{busy === entry.id ? (
									<LoaderCircle className="qp-spin" />
								) : icons[entry.path] ? (
									<img src={icons[entry.path]} alt="" draggable={false} />
								) : (
									<span className="tp-initial">{entry.name.charAt(0).toUpperCase()}</span>
								)}
							</span>
							<span className="tp-name">{entry.name}</span>
						</button>
					</li>
				))}
			</ul>
		);
	};

	return (
		<div className="qp" onClick={(e) => e.stopPropagation()}>
			<div className="qp-header">
				<button
					className="qp-icon-btn"
					onClick={onBack}
					aria-label={t("ui.bluetoothPanel.backToControls")}
				>
					<ChevronLeft />
				</button>
				<span className="qp-title">{t("notch.commandCenter.systemTray")}</span>
				<button
					className="qp-icon-btn"
					onClick={() => void load()}
					disabled={loading}
					aria-label={t("ui.trayPanel.refresh")}
					title={t("ui.trayPanel.refresh")}
				>
					<RefreshCw className={loading ? "qp-spin" : ""} />
				</button>
			</div>
			<div className="qp-body">{renderBody()}</div>
			{error && <div className="qp-error tp-error">{t("ui.trayPanel.actionFailed")}</div>}
			<button
				className="qp-footer"
				onClick={() =>
					invoke("open_system_action", { action: "taskbar-settings" }).catch(console.error)
				}
			>
				{t("ui.dock.taskbarSettings")}
			</button>
		</div>
	);
}
