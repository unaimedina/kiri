import { describe, expect, test } from "bun:test";
import { validateCatalog, type Catalog } from "./i18n-catalog";

const english: Catalog = {
	settings: { title: "Settings", greeting: "Hello {{name}}" },
	items_one: "{{count}} item",
	items_other: "{{count}} items"
};

describe("catalog validation", () => {
	test("partial and empty languages do not block releases", () => {
		expect(validateCatalog(english, {}, "fr")).toEqual([]);
		expect(validateCatalog(english, { settings: { title: "Paramètres" } }, "fr")).toEqual([]);
	});
	test("invalid roots, unknown sections, and bad messages fail validation", () => {
		for (const target of [
			null,
			[],
			{ unknown: {} },
			{ settings: "wrong" },
			{ settings: { title: " " } },
			{ settings: { greeting: "Bonjour {{wrong}}" } }
		]) {
			expect(validateCatalog(english, target, "fr").length).toBeGreaterThan(0);
		}
	});
	test("valid additional plural categories pass; typos fail", () => {
		expect(
			validateCatalog(
				english,
				{ items_few: "{{count}} предмета", items_many: "{{count}} предметов" },
				"ru"
			)
		).toEqual([]);
		expect(validateCatalog(english, { items_fwe: "{{count}} предмета" }, "ru").length).toBe(1);
	});
	test("repeated placeholders have set semantics", () => {
		expect(
			validateCatalog(english, { settings: { greeting: "{{name}}, bonjour {{name}}" } }, "fr")
		).toEqual([]);
	});
});
