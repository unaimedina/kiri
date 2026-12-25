import { describe, expect, test } from "bun:test";
import { placeholders, validateCatalog } from "./i18n-catalog";
import { cell, heading, isCurrent, renderReference } from "./i18n-reference";

const english = {
	greeting: "Hello, {{name}}",
	garden: {
		gate: "Gate",
		route: "From {{start}} to {{end}}",
		trees_one: "{{count}} tree",
		trees_other: "{{count}} trees"
	}
};

/** The paths of the problems in a French (or other) catalog. */
function problems(catalog: unknown, locale = "fr"): string[] {
	return validateCatalog(english, catalog, locale).map(({ path }) => path);
}

function garden(entries: object, locale?: string): string[] {
	return problems({ garden: entries }, locale);
}

describe("a catalog", () => {
	test("may lack anything", () => {
		expect(problems({})).toEqual([]);
		expect(garden({})).toEqual([]);
		expect(garden({ gate: "Portail" })).toEqual([]);
		expect(problems(english, "en")).toEqual([]);
	});

	test("must have English's structure", () => {
		for (const root of [null, [], "text", 4]) {
			expect(validateCatalog(english, root, "fr")).toEqual([
				{ path: "fr", message: "expected an object" }
			]);
		}
		for (const section of [null, ["Portail"], "Jardin"]) {
			expect(problems({ garden: section })).toEqual(["garden"]);
		}
		expect(garden({ gate: { text: "Portail" } })).toEqual(["garden.gate"]);
	});

	test("must not have keys of its own", () => {
		expect(problems({ shed: { door: "Porte", roof: "Toit" } })).toEqual(["shed"]);
		expect(garden({ fence: "Clôture" })).toEqual(["garden.fence"]);
		// Inherited names are no more known than any other.
		expect(garden({ toString: "x", constructor: "x" })).toEqual([
			"garden.toString",
			"garden.constructor"
		]);
		const reserved = JSON.parse('{"__proto__": {"gate": "x"}, "prototype": 1}');
		expect(problems(reserved)).toEqual(["__proto__", "prototype"]);
	});

	test("must have usable texts", () => {
		for (const bad of [null, 7, true, [], "", " \n\t"]) {
			expect(garden({ gate: bad, route: "{{start}}–{{end}}" })).toEqual(["garden.gate"]);
		}
	});

	test("must keep the placeholders", () => {
		expect(garden({ route: "{{ end }} ← {{start}}, {{end}}" })).toEqual([]);
		expect(garden({ gate: "Portail {{name}}" })).toEqual(["garden.gate"]);
		const [problem] = validateCatalog(
			english,
			{ garden: { route: "De {{start}} à {{fin}}" } },
			"fr"
		);
		expect(problem.path).toBe("garden.route");
		expect(problem.message).toContain("{{end}}, {{start}}");
	});

	test("may have the plural forms of its language", () => {
		const few = { trees_few: "{{count}} дерева" };
		expect(garden(few, "ru")).toEqual([]);
		expect(garden(few, "fr")).toEqual(["garden.trees_few"]);
		expect(garden({ trees_zero: "{{count}} arbre" })).toEqual([]);
		expect(garden({ trees_fwe: "{{count}} дерева" }, "ru")).toEqual(["garden.trees_fwe"]);
		expect(garden({ trees_many: "много" }, "ru")).toEqual(["garden.trees_many"]);
		expect(garden({ gate_many: "Portails" })).toEqual(["garden.gate_many"]);
	});
});

test("English is held to the same rules", () => {
	const broken = { a: "", b: 3, c: { d: ["x"] }, e: "fine" };
	const paths = validateCatalog(broken, broken, "en").map(({ path }) => path);
	expect(paths).toEqual(["a", "b", "c.d"]);
	// The other languages don't repeat English's mistakes.
	expect(validateCatalog(broken, { b: "trois" }, "fr")).toEqual([]);
});

test("placeholder names are ASCII words", () => {
	expect(placeholders("{{b_2}} {{ a }} {{b_2}}")).toEqual(["a", "b_2"]);
	expect(placeholders("{a} {{}} {{two words}} {{año}} {{a-b}}")).toEqual([]);
});

describe("the reference", () => {
	/** The page without its introduction. */
	function tables(catalog: object): string {
		const page = renderReference({ ...catalog });
		return page.slice(page.indexOf("\n## "));
	}

	test("lists each group once, in the order of the file", () => {
		const catalog = {
			hello: "Hello",
			ui: {
				wifiPanel: { join: "Join", advanced: { proxy: "Proxy" }, leave: "Leave" }
			}
		};
		expect(tables(catalog)).toBe(
			[
				"",
				"## Shared controls",
				"",
				"| Reference key | English text |",
				"| --- | --- |",
				"| `hello` | Hello |",
				"",
				"## Wi-Fi panel",
				"",
				"| Reference key | English text |",
				"| --- | --- |",
				"| `ui.wifiPanel.join` | Join |",
				"| `ui.wifiPanel.leave` | Leave |",
				"",
				"## Wi-Fi panel → Advanced",
				"",
				"| Reference key | English text |",
				"| --- | --- |",
				"| `ui.wifiPanel.advanced.proxy` | Proxy |",
				""
			].join("\n")
		);
	});

	test("starts with a note, one title and no other heading", () => {
		const page = renderReference({ a: "A" });
		const introduction = page.slice(0, page.indexOf("\n## ")).split("\n");
		expect(introduction[0]).toStartWith("<!-- ");
		expect(introduction.filter((line) => /^#/.test(line))).toHaveLength(1);
		expect(page).not.toContain("\r");
	});

	test("names the groups for people", () => {
		expect(heading("dock.preview")).toBe("Dock → Settings previews");
		expect(heading("common.mediaLayout")).toBe("Shared controls → Media Layout");
		expect(heading("ui.aboutTab")).toBe("Settings: About");
		expect(heading("shed.ui")).toBe("Shed → Ui");
		expect(heading("ui")).toBe("Additional interface text");
		expect(heading("constructor")).toBe("Constructor");
	});

	test("shows a text as it is, whatever it contains", () => {
		expect(cell("Salt & <b>pepper</b>")).toBe("Salt &amp; &lt;b&gt;pepper&lt;/b&gt;");
		expect(cell("{{TOTAL_SUM}} [*]")).toBe("{{TOTAL\\_SUM}} \\[\\*\\]");
		expect(cell("a|b `c` \\ &amp;")).toBe("a&#124;b &#96;c&#96; \\\\ &amp;amp;");
		expect(cell("one\ntwo\r\nthree")).toBe("one<br>two<br>three");
	});

	test("refuses what is not text", () => {
		expect(() => renderReference({ shed: { doors: 2 } })).toThrow("shed.doors");
	});

	test("is current whatever the line endings", () => {
		const page = renderReference(english);
		expect(isCurrent(page.replaceAll("\n", "\r\n"), page)).toBe(true);
		expect(isCurrent(`${page}\n`, page)).toBe(false);
	});
});
