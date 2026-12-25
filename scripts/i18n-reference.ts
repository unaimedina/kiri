/**
 * Writes `docs/TRANSLATION_REFERENCE.md`, the English messages as tables for
 * people who translate without opening the JSON.
 *
 * Usage:
 *   bun run i18n:reference            # writes the page
 *   bun run i18n:reference --check    # fails if the committed page is outdated
 */
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type Catalog, catalogDir, leaves, root } from "./i18n-catalog";

const PAGE = "docs/TRANSLATION_REFERENCE.md";

const INTRODUCTION = `<!-- Made from src/i18n/locales/en.json with \`bun run i18n:reference\`. Changes made here by hand are lost. -->
# Kiri's English texts

These are all the texts Kiri shows, for anyone who wants to translate some of them. Pick an area you know, translate as much or as little as you like, and send it in as described in [Help translate Kiri](../TRANSLATING.md). One area, or just a few phrases, is already a useful contribution.

Translate the right-hand column, **English text**. The **Reference key** on the left only tells us which message you mean, so it stays as it is. Anything in double braces, such as \`{{count}}\`, is a placeholder that Kiri replaces with a real value: keep it exactly as written, wherever it falls in your sentence.

The headings follow the way the texts are stored, not always the way the screens look, and one message can turn up in several places. Keys that end in \`_one\` and \`_other\` belong together: they are the singular and the plural of the same message.

The page is made from [\`en.json\`](../src/i18n/locales/en.json) and may contain texts that are not in the latest release yet. CI makes sure it matches that file.
`;

/** Names for the parts of a key that don't explain themselves. */
const NAMES: Record<string, string> = {
	aboutTab: "Settings: About",
	app: "Notch and system controls",
	appearanceTab: "Settings: Appearance",
	battery: "Battery status",
	batteryTooltip: "Battery tooltip",
	bluetoothPanel: "Bluetooth panel",
	calendar: "Calendar and timer",
	commandCenter: "Command Center",
	common: "Shared controls",
	connectedDevices: "Device groups",
	connectedDevicesPanel: "Connected devices panel",
	deviceLooks: "Device appearance",
	dock: "Dock",
	dockExtras: "Dock folders",
	dockTab: "Settings: Dock",
	featurePreview: "Settings previews",
	generalTab: "Settings: General",
	music: "Music controls",
	notch: "Notch",
	notchTab: "Settings: Notch",
	onboarding: "Welcome and setup",
	overlay: "Overlays",
	preview: "Settings previews",
	previewDock: "Dock preview",
	previewMediaPlayer: "Music preview",
	settings: "Settings",
	weather: "Weather",
	wifiPanel: "Wi-Fi panel"
};

/** The group of messages without one of their own. */
const TOP_LEVEL = "common";

function partName(part: string): string {
	if (Object.hasOwn(NAMES, part)) return NAMES[part];
	const words = part.replace(/([a-z])([A-Z])/g, "$1 $2");
	return words.charAt(0).toUpperCase() + words.slice(1);
}

/** The heading of a group; `ui` says nothing to a translator. */
export function heading(group: string): string {
	const parts = group.split(".");
	if (parts[0] === "ui") parts.shift();
	return parts.map(partName).join(" → ") || "Additional interface text";
}

const HTML: Record<string, string> = {
	"&": "&amp;",
	"<": "&lt;",
	">": "&gt;",
	"|": "&#124;",
	"`": "&#96;"
};

/** A message as a table cell that reads exactly like the message. */
export function cell(text: string): string {
	return text.replace(/\r?\n|[&<>|`\\*_[\]]/g, (found) => {
		if (found.endsWith("\n")) return "<br>";
		return HTML[found] ?? `\\${found}`;
	});
}

/** The whole page for an English catalog. */
export function renderReference(english: Catalog): string {
	const groups = new Map<string, string[]>();
	for (const [key, text] of leaves(english)) {
		if (typeof text !== "string") throw new Error(`${key} is not text`);
		const end = key.lastIndexOf(".");
		const group = end < 0 ? TOP_LEVEL : key.slice(0, end);
		const row = `| \`${key}\` | ${cell(text)} |\n`;
		const rows = groups.get(group);
		if (rows) rows.push(row);
		else groups.set(group, [row]);
	}
	let page = INTRODUCTION;
	for (const [group, rows] of groups) {
		page += `\n## ${heading(group)}\n\n`;
		page += "| Reference key | English text |\n| --- | --- |\n";
		page += rows.join("");
	}
	return page;
}

/** Git may check the page out with Windows line endings. */
export function isCurrent(page: string, expected: string): boolean {
	return page.replaceAll("\r\n", "\n") === expected;
}

if (import.meta.main) {
	const english = readFileSync(join(catalogDir, "en.json"), "utf8");
	const expected = renderReference(JSON.parse(english));
	const file = join(root, PAGE);
	if (!process.argv.includes("--check")) {
		writeFileSync(file, expected);
		console.log(`Wrote ${PAGE}.`);
	} else if (existsSync(file) && isCurrent(readFileSync(file, "utf8"), expected)) {
		console.log(`${PAGE} is up to date.`);
	} else {
		console.error(
			`${PAGE} doesn't match en.json. Run \`bun run i18n:reference\` and commit the file.`
		);
		process.exit(1);
	}
}
