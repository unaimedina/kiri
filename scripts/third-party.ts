/**
 * Writes `LICENSES/THIRD-PARTY.txt`: the licences of the icons, fonts and Rust crates that
 * `kiri.exe` contains. They ask for their text to go with every copy.
 *
 * Usage:
 *   bun run third-party            # writes the file
 *   bun run third-party --check    # fails if the committed file is outdated
 */
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

const root = join(import.meta.dir, "..");
const PAGE = "LICENSES/THIRD-PARTY.txt";
const PROGRAM = "kiri-app";
const RULE = "=".repeat(80);

interface Package {
	id: string;
	name: string;
	version: string;
	license: string | null;
	authors: string[];
	source: string | null;
	manifest_path: string;
}

interface Metadata {
	packages: Package[];
	resolve: { nodes: { id: string; deps: { pkg: string; dep_kinds: { kind: string | null }[] }[] }[] };
}

/** The crates linked into the program. What only builds or tests it doesn't count. */
function linkedCrates(): Package[] {
	const options = ["--format-version", "1", "--locked", "--filter-platform", "x86_64-pc-windows-msvc"];
	const output = execFileSync("cargo", ["metadata", ...options], {
		cwd: join(root, "native"),
		maxBuffer: 256 << 20,
		stdio: ["ignore", "pipe", "inherit"],
	});
	const { packages, resolve }: Metadata = JSON.parse(output.toString());
	const dependencies = new Map(resolve.nodes.map((node) => [node.id, node.deps]));
	const program = packages.find((crate) => crate.name === PROGRAM);
	if (!program) throw new Error(`${PROGRAM} is not in the workspace`);
	const linked = new Set([program.id]);
	for (const id of linked) {
		for (const { pkg, dep_kinds } of dependencies.get(id) ?? []) {
			if (dep_kinds.some(({ kind }) => kind === null)) linked.add(pkg);
		}
	}
	return packages
		.filter((crate) => linked.has(crate.id) && crate.source)
		.sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : a.version < b.version ? -1 : 1));
}

function licenceFiles(folder: string): string[] {
	if (!existsSync(folder)) return [];
	return readdirSync(folder, { withFileTypes: true })
		.filter((entry) => entry.isFile() && /licen[cs]e|^(copying|copyright|notice|third_party_notices)/i.test(entry.name))
		.map((entry) => join(folder, entry.name))
		.sort();
}

/** The texts that a crate asks to pass on. */
function textsOf(crate: Package): string[] {
	const folder = dirname(crate.manifest_path);
	let files = licenceFiles(folder);
	// With a choice of licences, MIT is enough.
	const mit = files.filter((file) => /mit/i.test(file.slice(folder.length)));
	if (!/\bAND\b/.test(crate.license ?? "") && mit.length > 0) files = mit;
	// A crate of a repository with several has the licence at the top.
	if (files.length === 0 && crate.source?.startsWith("git+")) {
		let up = folder;
		while (files.length === 0 && dirname(up) !== up) {
			up = dirname(up);
			files = licenceFiles(up);
		}
	}
	files.push(...licenceFiles(join(folder, "assets")));
	if (files.length > 0) return files.map(read);
	if (!crate.license?.includes("MIT")) throw new Error(`${crate.name} has no licence text`);
	return [mitText(crate.authors.join(", ") || `the authors of ${crate.name}`)];
}

function read(file: string): string {
	const lines = readFileSync(file, "utf8").replace(/^\uFEFF/, "").split(/\r?\n/);
	return lines.map((line) => line.trimEnd()).join("\n").trim();
}

/** For a crate that names the licence and leaves out its text. */
function mitText(holder: string): string {
	const [, ...terms] = read(join(root, "LICENSE")).split(/^Copyright .*$/m);
	return `MIT License\n\nCopyright (c) ${holder}${terms.join("")}`;
}

function page(): string {
	const users = new Map<string, string[]>();
	const add = (user: string, text: string) => users.set(text, [...(users.get(text) ?? []), user]);
	add("Lucide icons", read(join(root, "LICENSES", "Lucide.txt")));
	add("The Rust standard library", mitText("The Rust Project Contributors"));
	for (const crate of linkedCrates()) {
		for (const text of new Set(textsOf(crate))) add(`${crate.name} ${crate.version} (${crate.license})`, text);
	}
	const introduction =
		"Kiri contains the work below, under these licences.\n\n" +
		"Made with `bun run third-party`. Changes made here by hand are lost.";
	const sections = [...users].map(([text, names]) => `${names.join("\n")}\n\n${text}`);
	return `${[introduction, ...sections].join(`\n\n${RULE}\n\n`)}\n`;
}

const file = join(root, PAGE);
const wanted = page();
if (process.argv.includes("--check")) {
	const current = existsSync(file) ? readFileSync(file, "utf8").replaceAll("\r\n", "\n") : "";
	if (current !== wanted) {
		console.error(`${PAGE} is outdated: run \`bun run third-party\`.`);
		process.exit(1);
	}
	console.log(`${PAGE} is up to date.`);
} else {
	writeFileSync(file, wanted);
	console.log(`Wrote ${PAGE}.`);
}
