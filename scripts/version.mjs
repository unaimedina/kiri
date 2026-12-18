/**
 * Kiri's version tool. The root `VERSION` file is the single source of truth;
 * every other version field (npm, Tauri, both Cargo workspaces and their
 * lockfiles) is a copy kept in sync by this script.
 *
 * Usage:
 *   bun run version                      # print the current version
 *   bun run version <major|minor|patch>  # bump VERSION and sync every file
 *   bun run version <x.y.z>              # set VERSION and sync every file
 *   bun run version --sync               # re-sync every file from VERSION
 *   bun run version --check              # fail if any file disagrees with VERSION
 */
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const SEMVER = /^\d+\.\d+\.\d+$/;

/** Workspace crates whose lockfile entries carry the app version. */
const NATIVE_CRATES = ["bloom-app", "bloom-logic", "bloom-platform"];

const escape = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** Matches the version line of a `[[package]]` entry in a Cargo.lock. */
const lockEntry = (name) =>
	new RegExp(`(\\[\\[package\\]\\]\\r?\\nname = "${escape(name)}"\\r?\\nversion = ")([^"]*)(")`);

/** A JSON file whose top-level `version` is the app version. */
function jsonField(path) {
	return {
		path,
		read: (text) => JSON.parse(text).version,
		write: (text, version) => text.replace(/^(\s*"version":\s*")[^"]*(")/m, `$1${version}$2`)
	};
}

/** The first `version = "..."` after a TOML table header. */
function tomlField(path, table) {
	const pattern = new RegExp(`(^\\[${escape(table)}\\][^\\[]*?^version = ")([^"]*)(")`, "m");
	return {
		path,
		read: (text) => text.match(pattern)?.[2],
		write: (text, version) => text.replace(pattern, `$1${version}$3`)
	};
}

/** One or more workspace packages in a Cargo.lock. */
function lockField(path, names) {
	return names.map((name) => ({
		path,
		label: `${path} (${name})`,
		read: (text) => text.match(lockEntry(name))?.[2],
		write: (text, version) => text.replace(lockEntry(name), `$1${version}$3`)
	}));
}

export const FIELDS = [
	jsonField("package.json"),
	jsonField("src-tauri/tauri.conf.json"),
	tomlField("src-tauri/Cargo.toml", "package"),
	...lockField("src-tauri/Cargo.lock", ["bloom"]),
	tomlField("native/Cargo.toml", "workspace.package"),
	...lockField("native/Cargo.lock", NATIVE_CRATES)
];

/** Every file the version lives in, VERSION included. */
export const VERSION_FILES = ["VERSION", ...new Set(FIELDS.map((field) => field.path))];

const readText = (path) => readFileSync(resolve(root, path), "utf8");

export function currentVersion() {
	const version = readText("VERSION").trim();
	if (!SEMVER.test(version)) {
		throw new Error(`VERSION holds "${version}", expected major.minor.patch`);
	}
	return version;
}

export function nextVersion(current, request) {
	if (SEMVER.test(request)) return request;
	const [major, minor, patch] = current.split(".").map(Number);
	switch (request) {
		case "major":
			return `${major + 1}.0.0`;
		case "minor":
			return `${major}.${minor + 1}.0`;
		case "patch":
			return `${major}.${minor}.${patch + 1}`;
		default:
			throw new Error(`Expected major, minor, patch or x.y.z, got "${request}"`);
	}
}

/** Returns the fields that disagree with `version`, as `{ label, found }`. */
export function mismatches(version) {
	return FIELDS.flatMap((field) => {
		const found = field.read(readText(field.path));
		return found === version ? [] : [{ label: field.label ?? field.path, found }];
	});
}

/** Writes `version` to VERSION and every synced field. */
export function setVersion(version) {
	if (!SEMVER.test(version)) throw new Error(`Not a major.minor.patch version: ${version}`);
	const eol = readText("VERSION").includes("\r\n") ? "\r\n" : "\n";
	writeFileSync(resolve(root, "VERSION"), version + eol);
	for (const field of FIELDS) {
		const path = resolve(root, field.path);
		const before = readFileSync(path, "utf8");
		if (field.read(before) === undefined) {
			throw new Error(`Could not find the version in ${field.label ?? field.path}`);
		}
		const after = field.write(before, version);
		if (after !== before) writeFileSync(path, after);
	}
	const left = mismatches(version);
	if (left.length > 0) {
		throw new Error(`Failed to update: ${left.map((m) => m.label).join(", ")}`);
	}
}

function main(args) {
	const [arg] = args;
	if (!arg) {
		console.log(currentVersion());
		return;
	}
	if (arg === "--check") {
		const version = currentVersion();
		const left = mismatches(version);
		if (left.length > 0) {
			for (const { label, found } of left) {
				console.error(`  ${label}: ${found ?? "not found"} (VERSION is ${version})`);
			}
			console.error("Version files are out of sync. Run 'bun run version --sync' and commit.");
			process.exit(1);
		}
		console.log(`All version files agree on ${version}.`);
		return;
	}
	const version = arg === "--sync" ? currentVersion() : nextVersion(currentVersion(), arg);
	setVersion(version);
	console.log(`Kiri is now ${version} in ${VERSION_FILES.join(", ")}.`);
}

if (import.meta.main ?? process.argv[1] === fileURLToPath(import.meta.url)) {
	try {
		main(process.argv.slice(2));
	} catch (error) {
		console.error(error.message);
		process.exit(1);
	}
}
