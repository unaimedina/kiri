/**
 * Decides whether `main` should be released and as which version, from the
 * conventional commits since the last `kiri-v*` tag. The Release workflow runs
 * it on every push to `main`.
 *
 * Rules (commits are filtered like the changelog: merges, housekeeping types,
 * release/ci/deps scopes and commits that only touch docs, `.github/`,
 * `website/` or Markdown files never count):
 *   - a breaking change (`type!:` or a `BREAKING CHANGE:` footer) bumps major,
 *     or minor while the version is below 1.0.0
 *   - `feat` bumps minor
 *   - `fix`, `perf` and `revert` bump patch
 *   - anything else (chore, docs, ci, style, test, refactor, build, ...) does
 *     not release
 * `VERSION` is released as is when it has no tag yet: the first release, or a
 * version set by hand with `bun run version <x.y.z>` and pushed to `main`.
 *
 * Usage:
 *   bun run next-version    # prints release=, version=, tag=, previous=, bump=, prerelease=
 */
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import {
	HEADER,
	INTERNAL_SCOPE,
	lastTag,
	onlyNonApp,
	SKIPPED_TYPES,
	TAG_PREFIX
} from "./changelog.mjs";
import { currentVersion, nextVersion, root } from "./version.mjs";

const RANK = { patch: 1, minor: 2, major: 3 };
const PATCH_TYPES = new Set(["fix", "perf", "revert"]);
const BREAKING_FOOTER = /^BREAKING[ -]CHANGE: /m;

/**
 * Parses `git log --format=%x1e%s%x1f%b%x1f --name-only` output into
 * `{ subject, body, files }` commits.
 */
export function parseLog(log) {
	return log
		.split("\x1e")
		.slice(1)
		.map((chunk) => {
			const [subject = "", body = "", names = ""] = chunk.split("\x1f");
			return {
				subject: subject.trim(),
				body: body.trim(),
				files: names
					.split(/\r?\n/)
					.map((file) => file.trim())
					.filter(Boolean)
			};
		});
}

/** The bump one commit asks for (`major`, `minor`, `patch`) or null. */
export function classify({ subject, body = "", files = [] }) {
	if (onlyNonApp(files)) return null;
	const match = subject.match(HEADER);
	const type = match?.[1].toLowerCase();
	if (type && SKIPPED_TYPES.has(type)) return null;
	if (match?.[2] && INTERNAL_SCOPE.test(match[2])) return null;
	if (match?.[3] || BREAKING_FOOTER.test(body)) return "major";
	if (type === "feat") return "minor";
	if (type && PATCH_TYPES.has(type)) return "patch";
	return null;
}

/** The largest bump asked for by `commits`, or null when none releases. */
export function bumpFor(commits) {
	let best = null;
	for (const commit of commits) {
		const bump = classify(commit);
		if (bump && (!best || RANK[bump] > RANK[best])) best = bump;
	}
	return best;
}

const parse = (version) => version.split(".").map(Number);

/** Negative, zero or positive as `a` is below, equal to or above `b`. */
export function compare(a, b) {
	const [x, y] = [parse(a), parse(b)];
	for (let i = 0; i < 3; i++) if (x[i] !== y[i]) return x[i] - y[i];
	return 0;
}

/** Applies `bump` to `version`; breaking changes bump minor below 1.0.0. */
export function applyBump(version, bump) {
	const effective = bump === "major" && parse(version)[0] === 0 ? "minor" : bump;
	return nextVersion(version, effective);
}

/**
 * Plans the release. `version` is the `VERSION` file, `tagVersion` the version
 * of the last `kiri-v*` tag (null before the first release) and `commits` the
 * commits since that tag.
 */
export function plan({ version, tagVersion, commits }) {
	const result = (release, next, bump) => ({
		release,
		version: next,
		bump,
		prerelease: parse(next)[0] === 0
	});
	if (!tagVersion) return result(true, version, "initial");
	const order = compare(version, tagVersion);
	if (order < 0) {
		throw new Error(`VERSION (${version}) is below the last release (${tagVersion})`);
	}
	if (order > 0) return result(true, version, "manual");
	const bump = bumpFor(commits);
	return bump ? result(true, applyBump(version, bump), bump) : result(false, version, "none");
}

const git = (...args) =>
	execFileSync("git", args, { cwd: root, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });

function main() {
	const tag = lastTag();
	const commits = tag
		? parseLog(
				git("log", `${tag}..HEAD`, "--no-merges", "--format=%x1e%s%x1f%b%x1f", "--name-only")
			)
		: [];
	const result = plan({
		version: currentVersion(),
		tagVersion: tag ? tag.slice(TAG_PREFIX.length) : null,
		commits
	});
	const nextTag = `${TAG_PREFIX}${result.version}`;
	if (result.release && git("tag", "--list", nextTag).trim()) {
		throw new Error(`Tag ${nextTag} already exists`);
	}
	const lines = {
		release: result.release,
		version: result.version,
		tag: nextTag,
		previous: tag ?? "",
		bump: result.bump,
		prerelease: result.prerelease
	};
	for (const [key, value] of Object.entries(lines)) console.log(`${key}=${value}`);
}

if (import.meta.main ?? process.argv[1] === fileURLToPath(import.meta.url)) {
	try {
		main();
	} catch (error) {
		console.error(error.message);
		process.exit(1);
	}
}
