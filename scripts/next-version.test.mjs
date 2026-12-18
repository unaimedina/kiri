import assert from "node:assert/strict";
import { test } from "node:test";
import { applyBump, bumpFor, classify, compare, parseLog, plan } from "./next-version.mjs";

const commit = (subject, files = ["native/src/main.rs"], body = "") => ({ subject, body, files });

test("feat bumps minor", () => {
	assert.equal(classify(commit("feat: add a clock")), "minor");
	assert.equal(classify(commit("feat(notch): add a clock")), "minor");
});

test("fix, perf and revert bump patch", () => {
	assert.equal(classify(commit("fix: keep the dock above")), "patch");
	assert.equal(classify(commit("perf(dock): cache icons")), "patch");
	assert.equal(classify(commit('revert: "feat: add a clock"')), "patch");
});

test("housekeeping types do not release", () => {
	for (const type of ["chore", "docs", "ci", "style", "test", "refactor", "build"]) {
		assert.equal(classify(commit(`${type}: tidy up`)), null, type);
	}
	assert.equal(classify(commit("Update the dock")), null);
});

test("breaking changes bump major", () => {
	assert.equal(classify(commit("feat!: new settings format")), "major");
	assert.equal(classify(commit("fix(settings)!: drop old keys")), "major");
	assert.equal(classify(commit("refactor!: rename the binary")), "major");
	assert.equal(
		classify(
			commit(
				"feat: new settings format",
				undefined,
				"Details.\n\nBREAKING CHANGE: old keys are gone"
			)
		),
		"major"
	);
	assert.equal(classify(commit("fix: x", undefined, "BREAKING-CHANGE: y")), "major");
	assert.equal(
		classify(commit("fix: x", undefined, "mentions a breaking change in prose")),
		"patch"
	);
});

test("filtered commits do not release", () => {
	assert.equal(classify(commit("feat: describe the dock", ["README.md", "docs/dock.md"])), null);
	assert.equal(classify(commit("fix: workflow", [".github/workflows/build.yml"])), null);
	assert.equal(classify(commit("feat(release): automatic releases")), null);
	assert.equal(classify(commit("fix(deps): bump gpui")), null);
	assert.equal(classify(commit("chore(release): v0.2.0")), null);
	assert.equal(classify(commit("chore!: drop a script")), null);
});

test("bumpFor picks the largest bump", () => {
	assert.equal(bumpFor([]), null);
	assert.equal(bumpFor([commit("docs: x"), commit("chore: y")]), null);
	assert.equal(bumpFor([commit("fix: a"), commit("docs: b")]), "patch");
	assert.equal(bumpFor([commit("fix: a"), commit("feat: b"), commit("perf: c")]), "minor");
	assert.equal(bumpFor([commit("feat: a"), commit("fix!: b")]), "major");
});

test("breaking changes bump minor below 1.0.0", () => {
	assert.equal(applyBump("0.4.2", "major"), "0.5.0");
	assert.equal(applyBump("1.4.2", "major"), "2.0.0");
	assert.equal(applyBump("0.4.2", "minor"), "0.5.0");
	assert.equal(applyBump("0.4.2", "patch"), "0.4.3");
});

test("compare orders versions numerically", () => {
	assert.ok(compare("0.10.0", "0.9.9") > 0);
	assert.ok(compare("1.0.0", "1.0.1") < 0);
	assert.equal(compare("2.3.4", "2.3.4"), 0);
});

test("first release ships VERSION as is", () => {
	assert.deepEqual(plan({ version: "0.1.0", tagVersion: null, commits: [] }), {
		release: true,
		version: "0.1.0",
		bump: "initial",
		prerelease: true
	});
});

test("a hand-set VERSION above the last tag ships as is", () => {
	const result = plan({ version: "1.0.0", tagVersion: "0.3.1", commits: [commit("docs: x")] });
	assert.equal(result.release, true);
	assert.equal(result.version, "1.0.0");
	assert.equal(result.bump, "manual");
	assert.equal(result.prerelease, false);
});

test("VERSION below the last tag is an error", () => {
	assert.throws(() => plan({ version: "0.1.0", tagVersion: "0.2.0", commits: [] }));
});

test("plan bumps from the last tag", () => {
	assert.deepEqual(plan({ version: "0.1.0", tagVersion: "0.1.0", commits: [commit("fix: a")] }), {
		release: true,
		version: "0.1.1",
		bump: "patch",
		prerelease: true
	});
	assert.equal(
		plan({ version: "0.1.0", tagVersion: "0.1.0", commits: [commit("feat!: a")] }).version,
		"0.2.0"
	);
	assert.equal(
		plan({ version: "1.2.3", tagVersion: "1.2.3", commits: [commit("feat!: a")] }).version,
		"2.0.0"
	);
});

test("plan skips when nothing releasable landed", () => {
	const result = plan({
		version: "0.1.0",
		tagVersion: "0.1.0",
		commits: [commit("ci: x"), commit("docs: y")]
	});
	assert.equal(result.release, false);
	assert.equal(result.version, "0.1.0");
	assert.equal(result.bump, "none");
});

test("parseLog reads subjects, bodies and files", () => {
	const log =
		"\x1efeat: a\x1fbody line\n\nBREAKING CHANGE: b\x1f\n\nnative/src/a.rs\nREADME.md\n" +
		"\x1efix: c\x1f\x1f\n\nnative/src/c.rs\n" +
		"\x1edocs: d\x1f\x1f\n";
	assert.deepEqual(parseLog(log), [
		{
			subject: "feat: a",
			body: "body line\n\nBREAKING CHANGE: b",
			files: ["native/src/a.rs", "README.md"]
		},
		{ subject: "fix: c", body: "", files: ["native/src/c.rs"] },
		{ subject: "docs: d", body: "", files: [] }
	]);
	assert.equal(bumpFor(parseLog(log)), "major");
});
