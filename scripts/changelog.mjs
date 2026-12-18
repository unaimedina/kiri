/**
 * Builds CHANGELOG.md entries from conventional commits.
 *
 * Commits are read from the last `kiri-v*` tag reachable from HEAD (or, before
 * the first Kiri release, from the last commit of the Bloom era) and grouped
 * into Features (`feat`), Fixes (`fix`) and Other. Housekeeping types
 * (chore, ci, docs, build, style, test), merges and commits that only touch
 * docs, `.github/`, `website/` or Markdown files are left out, the same filter
 * the release notes have always used.
 *
 * Usage:
 *   bun run changelog                     # print unreleased changes
 *   bun run changelog --release <x.y.z>   # add a <x.y.z> section to CHANGELOG.md
 *   bun run changelog --print <x.y.z>     # print the <x.y.z> section's body
 */
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const changelogPath = resolve(root, "CHANGELOG.md");

export const TAG_PREFIX = "kiri-v";
/** Last commit inherited from Bloom; Kiri's history starts after it. */
const KIRI_BASE = "2e165f0cbe2d4ed12d384a3ab5f7874a9ee4dcc5";

export const SKIPPED_TYPES = new Set(["chore", "ci", "docs", "build", "style", "test"]);
/** A conventional-commit subject: `type(scope)!: description`. */
export const HEADER = /^(\w+)(?:\(([^)]*)\))?(!)?: (.+)$/;
/** Release-plumbing scopes; not user-facing even when typed feat/fix. */
export const INTERNAL_SCOPE = /^(release|ci|deps)$/;

const git = (...args) =>
	execFileSync("git", args, { cwd: root, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });

let cachedTag;
/** The last `kiri-v*` tag reachable from HEAD, or null before the first release. */
export function lastTag() {
	if (cachedTag === undefined) {
		try {
			cachedTag = git("describe", "--tags", "--abbrev=0", "--match", `${TAG_PREFIX}*`).trim();
		} catch {
			cachedTag = null;
		}
	}
	return cachedTag;
}

/** True when every file is documentation or repository plumbing. */
export const onlyNonApp = (files) =>
	files.length > 0 &&
	files.every(
		(file) =>
			file.startsWith(".github/") ||
			file.startsWith("docs/") ||
			file.startsWith("website/") ||
			file.endsWith(".md")
	);

/** Commits since the last Kiri tag, grouped for the changelog. */
export function collect(range = `${lastTag() ?? KIRI_BASE}..HEAD`) {
	const log = git("log", range, "--no-merges", "--format=%x1e%s", "--name-only");
	const groups = { features: [], fixes: [], other: [] };
	for (const chunk of log.split("\x1e").slice(1)) {
		const [subject, ...rest] = chunk.split(/\r?\n/);
		const files = rest.filter(Boolean);
		if (onlyNonApp(files)) continue;
		const match = subject.match(HEADER);
		const type = match?.[1].toLowerCase();
		if (type && SKIPPED_TYPES.has(type)) continue;
		// Release-plumbing commits are not user-facing even when typed feat/fix.
		if (match?.[2] && INTERNAL_SCOPE.test(match[2])) continue;
		const scope = match?.[2] ? `**${match[2]}:** ` : "";
		const breaking = match?.[3] ? " (breaking)" : "";
		const line = match ? `${scope}${match[4]}${breaking}` : subject;
		if (type === "feat") groups.features.push(line);
		else if (type === "fix") groups.fixes.push(line);
		else groups.other.push(line);
	}
	return groups;
}

export function render(groups) {
	const sections = [
		["Features", groups.features],
		["Fixes", groups.fixes],
		["Other", groups.other]
	]
		.filter(([, lines]) => lines.length > 0)
		.map(([title, lines]) => `### ${title}\n\n${lines.map((line) => `- ${line}`).join("\n")}`);
	return sections.length > 0 ? sections.join("\n\n") : "No user-facing changes.";
}

const sectionHeading = (version) => new RegExp(`^## ${version.replace(/\./g, "\\.")}(?: |$)`, "m");

function readChangelog() {
	return existsSync(changelogPath) ? readFileSync(changelogPath, "utf8").replace(/\r\n/g, "\n") : "";
}

/** The body of the `version` section in CHANGELOG.md, or null. */
export function section(version) {
	const text = readChangelog();
	const start = text.search(sectionHeading(version));
	if (start === -1) return null;
	const body = text.slice(text.indexOf("\n", start) + 1);
	const end = body.search(/^## /m);
	return (end === -1 ? body : body.slice(0, end)).trim();
}

/**
 * Adds a section for `version` above the previous release. Leaves an existing
 * section alone, so a hand-edited entry is never overwritten. Returns true when
 * the file changed.
 */
export function release(version, date = new Date().toISOString().slice(0, 10)) {
	const text = readChangelog();
	if (sectionHeading(version).test(text)) return false;
	const entry = `## ${version} - ${date}\n\n${render(collect())}\n\n`;
	const first = text.search(/^## /m);
	const next =
		first === -1
			? `${text.trimEnd() || "# Changelog"}\n\n${entry}`
			: text.slice(0, first) + entry + text.slice(first);
	writeFileSync(changelogPath, next.trimEnd() + "\n");
	return true;
}

function main(args) {
	const [flag, version] = args;
	if (!flag) {
		const from = lastTag() ?? "the start of Kiri";
		console.log(`## Unreleased (since ${from})\n\n${render(collect())}`);
		return;
	}
	if (!/^\d+\.\d+\.\d+$/.test(version ?? "")) {
		throw new Error("Usage: bun run changelog [--release|--print <x.y.z>]");
	}
	if (flag === "--print") {
		const body = section(version);
		if (body === null) throw new Error(`CHANGELOG.md has no ${version} section`);
		console.log(body);
	} else if (flag === "--release") {
		console.log(
			release(version)
				? `Added ${version} to CHANGELOG.md.`
				: `CHANGELOG.md already has ${version}; left as is.`
		);
	} else {
		throw new Error(`Unknown option ${flag}`);
	}
}

if (import.meta.main ?? process.argv[1] === fileURLToPath(import.meta.url)) {
	try {
		main(process.argv.slice(2));
	} catch (error) {
		console.error(error.message);
		process.exit(1);
	}
}
