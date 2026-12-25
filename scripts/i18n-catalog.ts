/**
 * The rules for a translation catalog, shared by the check, the reference and
 * their tests. The app applies the same rules when it looks a message up
 * (`native/crates/kiri-app/src/i18n/message.rs`), so what passes here is shown.
 */
import { join } from "node:path";
import { fileURLToPath } from "node:url";

export type Catalog = { [key: string]: unknown };

/** An entry that can't be used, by its dotted path (or the file, for the root). */
export type Problem = { path: string; message: string };

export const root = fileURLToPath(new URL("..", import.meta.url));
export const catalogDir = join(root, "src/i18n/locales");

/** Names with a meaning of their own in JavaScript objects. */
const RESERVED = new Set(["__proto__", "prototype", "constructor"]);

export function isObject(value: unknown): value is Catalog {
	return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** The placeholder names of a message, sorted, each once. */
export function placeholders(text: string): string[] {
	const names = [...text.matchAll(/\{\{\s*([A-Za-z0-9_]+)\s*\}\}/g)].map((match) => match[1]);
	return [...new Set(names)].sort();
}

/** Every leaf of a catalog with its dotted key, in file order. */
export function* leaves(catalog: Catalog, parent = ""): Generator<[key: string, value: unknown]> {
	for (const [name, value] of Object.entries(catalog)) {
		const key = parent + name;
		if (isObject(value)) yield* leaves(value, `${key}.`);
		else yield [key, value];
	}
}

/**
 * Compares a catalog with the English one. Whatever is missing is fine, since
 * it is shown in English; whatever is there must be usable.
 */
export function validateCatalog(english: Catalog, catalog: unknown, locale: string): Problem[] {
	const forms = pluralForms(locale);
	const problems: Problem[] = [];

	const visit = (reference: unknown, value: unknown, path: string) => {
		const problem = (message: string) => problems.push({ path, message });
		if (!isObject(reference)) {
			const wrong = messageProblem(reference, value);
			if (wrong) problem(wrong);
			return;
		}
		if (!isObject(value)) {
			problem("expected an object");
			return;
		}
		for (const name of Object.keys(value)) {
			const child = path === locale ? name : `${path}.${name}`;
			const counterpart = RESERVED.has(name) ? undefined : englishFor(reference, name, forms);
			if (counterpart === undefined) {
				problems.push({ path: child, message: "unknown key" });
			} else {
				visit(counterpart, value[name], child);
			}
		}
	};

	visit(english, catalog, locale);
	return problems;
}

/** The endings a counted message may have in a locale. */
function pluralForms(locale: string): Set<string> {
	const forms = new Set<string>(["zero"]);
	try {
		const rules = new Intl.PluralRules(locale).resolvedOptions();
		for (const form of rules.pluralCategories) forms.add(form);
	} catch {
		// Not a language tag: a file name like that isn't registered either.
	}
	return forms;
}

/**
 * What an entry is measured against. A language may need plural forms English
 * lacks; those follow English's `_other`.
 */
function englishFor(group: Catalog, name: string, forms: Set<string>): unknown {
	if (Object.hasOwn(group, name)) return group[name];
	const end = name.lastIndexOf("_");
	if (end < 0 || !forms.has(name.slice(end + 1))) return undefined;
	const other = `${name.slice(0, end)}_other`;
	const text = Object.hasOwn(group, other) ? group[other] : undefined;
	return typeof text === "string" ? text : undefined;
}

function messageProblem(english: unknown, value: unknown): string | undefined {
	if (typeof value !== "string") return "expected text";
	if (!value.trim()) return "empty text; leave the entry out to use English";
	// A broken English message is reported for English, not for every language.
	if (typeof english !== "string") return undefined;
	const expected = placeholders(english);
	if (placeholders(value).join() === expected.join()) return undefined;
	const list = expected.map((name) => `{{${name}}}`).join(", ");
	return `expected placeholders: ${list || "none"}`;
}
