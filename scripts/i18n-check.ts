import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { flatten, isObject, validateCatalog, type Catalog } from "./i18n-catalog";

const root = join(import.meta.dir, "..");
const directory = join(root, "src", "i18n", "locales");
const en = JSON.parse(readFileSync(join(directory, "en.json"), "utf8")) as Catalog;
const reference = flatten(en);
const errors = validateCatalog(en, en, "en").map((issue) => `en: ${issue}`);
// Both crates embed the catalogs by path; English comes first in each.
const registries = [
	"native/crates/kiri-app/src/i18n/mod.rs",
	"native/crates/kiri-platform/src/i18n.rs"
].map((path) => ({ path, source: readFileSync(join(root, path), "utf8") }));

for (const name of readdirSync(directory)
	.filter((name) => name.endsWith(".json"))
	.sort()) {
	const locale = name.slice(0, -5);
	for (const { path, source } of registries)
		if (!source.includes(`src/i18n/locales/${name}"`))
			errors.push(`${locale}: register this language in ${path}`);
	try {
		const catalog: unknown = JSON.parse(readFileSync(join(directory, name), "utf8"));
		errors.push(...validateCatalog(en, catalog, locale).map((issue) => `${locale}: ${issue}`));
		const translated = flatten(catalog);
		const missing = [...reference.keys()].filter((key) => !translated.has(key));
		console.log(
			`${locale}: ${reference.size - missing.length}/${reference.size} English messages covered; ${missing.length} use English fallback`
		);
		if (process.argv.includes("--missing") && locale !== "en")
			for (const key of missing) console.log(`  ${key}`);
	} catch (error) {
		errors.push(`${locale}: ${String(error)}`);
	}
}

if (!isObject(en) || reference.size === 0)
	errors.push("English source catalog must contain messages");
if (errors.length) {
	console.error(`\nTranslation check failed:\n${errors.map((error) => `- ${error}`).join("\n")}`);
	process.exit(1);
}
console.log(
	`Translation check passed: ${reference.size} English messages. Partial languages are allowed.`
);
