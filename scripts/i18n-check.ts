/**
 * Checks the translation catalogs in `src/i18n/locales`: each must be usable
 * JSON that follows the English one, and be registered in both crates that
 * bundle it. Untranslated messages are only counted.
 *
 * Usage:
 *   bun run i18n:check              # problems and coverage
 *   bun run i18n:check --missing    # also lists what each language lacks
 */
import { readdirSync, readFileSync } from "node:fs";
import { basename, join } from "node:path";
import { type Catalog, catalogDir, isObject, leaves, root, validateCatalog } from "./i18n-catalog";

/** The Rust files that embed every catalog. */
const REGISTRIES = [
	"native/crates/kiri-app/src/i18n/mod.rs",
	"native/crates/kiri-platform/src/i18n.rs"
];

const listMissing = process.argv.includes("--missing");
const problems: string[] = [];

function read(locale: string): unknown {
	try {
		return JSON.parse(readFileSync(join(catalogDir, `${locale}.json`), "utf8"));
	} catch (error) {
		problems.push(`${locale}: can't be read: ${(error as Error).message}`);
		return undefined;
	}
}

const locales = readdirSync(catalogDir)
	.filter((file) => file.endsWith(".json"))
	.map((file) => basename(file, ".json"))
	.sort();
const catalogs = new Map(locales.map((locale) => [locale, read(locale)]));
if (!catalogs.has("en")) problems.push("en: en.json is missing");

for (const file of REGISTRIES) {
	const source = readFileSync(join(root, file), "utf8");
	for (const locale of locales) {
		if (!source.includes(`src/i18n/locales/${locale}.json"`)) {
			problems.push(`${locale}: not registered in ${file}`);
		}
	}
}

// Without a usable English there is nothing to measure the others against.
const source = catalogs.get("en");
const english: Catalog | undefined = isObject(source) ? source : undefined;
const messages = english ? [...leaves(english)].map(([key]) => key) : [];
if (source !== undefined && !messages.length) {
	problems.push("en: has no messages");
}

if (english && messages.length) {
	for (const [locale, catalog] of catalogs) {
		if (catalog === undefined) continue;
		for (const { path, message } of validateCatalog(english, catalog, locale)) {
			problems.push(`${locale}: ${path}: ${message}`);
		}
		reportCoverage(locale, isObject(catalog) ? catalog : {});
	}
}

/** Extra plural forms don't count: only English's own messages are asked for. */
function reportCoverage(locale: string, catalog: Catalog) {
	const present = new Set([...leaves(catalog)].map(([key]) => key));
	const missing = messages.filter((key) => !present.has(key));
	const covered = messages.length - missing.length;
	console.log(
		`${locale}: ${covered} of ${messages.length} messages, ${missing.length} shown in English`
	);
	if (listMissing && locale !== "en") {
		for (const key of missing) console.log(`  ${key}`);
	}
}

if (problems.length) {
	console.error(`\n${problems.length} problem(s) in the translations:`);
	for (const problem of problems) console.error(`  ${problem}`);
	process.exit(1);
}
console.log(`Translations are fine (${messages.length} English messages).`);
