/**
 * Manual fallback: releases are normally cut by the Release workflow on every
 * push to main (see scripts/next-version.mjs). This cuts one by hand: sets the
 * version everywhere, adds the CHANGELOG.md section, commits
 * `chore(release): v<version>` and tags `kiri-v<version>`. Nothing leaves the
 * machine unless `--push` is given; pushing the tag makes the Release workflow
 * publish it.
 *
 * Usage:
 *   bun run release <major|minor|patch|x.y.z> [--push]
 *
 * Must run on main with a clean working tree. Review the commit (and edit the
 * changelog with `git commit --amend` if needed) before pushing.
 */
import { execFileSync } from "node:child_process";
import { release as addChangelogSection, TAG_PREFIX } from "./changelog.mjs";
import { currentVersion, nextVersion, root, setVersion, VERSION_FILES } from "./version.mjs";

const args = process.argv.slice(2);
const push = args.includes("--push");
const request = args.find((arg) => !arg.startsWith("--"));

const git = (...gitArgs) =>
	execFileSync("git", gitArgs, { cwd: root, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] });
const run = (...gitArgs) => execFileSync("git", gitArgs, { cwd: root, stdio: "inherit" });
const fail = (message) => {
	console.error(message);
	process.exit(1);
};

if (!request) fail("Usage: bun run release <major|minor|patch|x.y.z> [--push]");

let version;
try {
	version = nextVersion(currentVersion(), request);
} catch (error) {
	fail(error.message);
}
const tag = `${TAG_PREFIX}${version}`;

const branch = git("rev-parse", "--abbrev-ref", "HEAD").trim();
if (branch !== "main") fail(`Releases must be cut from main (currently on ${branch}).`);
if (git("status", "--porcelain").trim()) fail("The working tree is not clean; commit or stash first.");
if (git("tag", "--list", tag).trim()) fail(`Tag ${tag} already exists.`);

setVersion(version);
addChangelogSection(version);

const files = [...VERSION_FILES, "CHANGELOG.md"];
run("add", "--", ...files);
if (git("diff", "--cached", "--name-only").trim()) {
	run("commit", "-m", `chore(release): v${version}`);
} else {
	console.log(`Version files and changelog already at ${version}; tagging HEAD.`);
}
run("tag", "-a", tag, "-m", `Kiri ${version}`);

if (push) {
	run("push", "origin", "main");
	run("push", "origin", tag);
	console.log(`${tag} pushed. The Release workflow will build and publish it.`);
} else {
	console.log(`Created ${tag} locally. Push with: git push origin main ${tag}`);
}
