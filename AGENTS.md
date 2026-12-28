# AGENTS.md

Kiri is a desktop shell for Windows: a dock in place of the taskbar, a notch at the top of the screen and a Start menu. `native/` is a Rust workspace of three crates (`kiri-app`, `kiri-platform`, `kiri-logic`) with its UI on Rune; `native/ARCHITECTURE.md` explains it. The program also embeds the texts in `src/i18n/locales/` and the images in `public/`. The tools in `scripts/` run on Bun, and CI on `windows-latest`.

## Commands

Run from the repo root unless noted. Bun 1.4.0; Rust 1.100.0 (`native/rust-toolchain.toml`).

- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo test --workspace --locked` in `native/` — the native app's gates (run by `build.yml`). `cargo run -p kiri-app` runs it; `KIRI_INSTANCE=dev` gives a shell-only instance beside an installed Kiri

- `bun run installer` — builds the MSI installer (`installer/build.ps1`: `native/target/release/kiri.exe` → `native/target/installer/kiri-<VERSION>-x64.msi` + `.sha256`, ICE-validated). Needs the pinned WiX v5 CLI: `dotnet tool install --global wix --version 5.0.2` and `wix extension add -g WixToolset.UI.wixext/5.0.2 WixToolset.Util.wixext/5.0.2`; build the exe first (`cargo build --release` in `native/`). `installer/test.ps1` installs, upgrades and uninstalls it for the current user (CI only; it refuses to run elsewhere without `-Force`). Never change the `UpgradeCode` or the component GUIDs in `installer/kiri.wxs`. The MSI is not code-signed
- `bun install` — installs what the scripts need. `bun.lock` is the only lockfile: never add a `package-lock.json`. CI installs with `--frozen-lockfile`
- `bun run i18n:check` — reads every catalog. Broken JSON, unknown keys, empty texts, wrong placeholders or a language that a crate forgot to register are errors; texts without a translation are only counted, as the app shows them in English. The keys written in `t!` calls are checked by a `kiri-app` test
- `bun run i18n:reference` — writes `docs/TRANSLATION_REFERENCE.md` from the English texts. Run it after changing one and commit the result; CI runs it with `--check`
- `bun run i18n:test` — tests of those two scripts. How the app falls back, fills in values and picks plurals is tested in `kiri-app`
- `bun run third-party` — writes `LICENSES/THIRD-PARTY.txt`, the licences of the crates, icons and fonts in the program. Run it after changing `native/Cargo.lock`; the build runs it with `--check`
- Versioning: Kiri uses SemVer from `0.1.0` (older `v3.x` tags are history, not Kiri releases). The root `VERSION` file is the single source of truth; `package.json`, `native/Cargo.toml` (workspace) and `native/Cargo.lock` are synced from it. Never edit those version fields by hand
- `bun run version [major|minor|patch|x.y.z]` — prints, bumps or sets the version and syncs every file (`bump` is an alias). `bun run version --check` fails if any file disagrees with `VERSION` (runs in CI); `--sync` rewrites them from `VERSION`
- `bun run changelog` — prints unreleased changes since the last `kiri-v*` tag from conventional commits; `--release <x.y.z>` adds that section to `CHANGELOG.md` (an existing section is kept), `--print <x.y.z>` prints it (used for the GitHub release notes)
- Releases are automatic: `.github/workflows/release.yml` runs on pushes to `main` that change what the native app is built from (its `paths` list: `native/`, `installer/`, the embedded files, `VERSION`…); docs and website pushes start nothing and are counted by the next run. It tests the release scripts, runs `scripts/next-version.mjs` (`bun run next-version`) on the conventional commits since the last `kiri-v*` tag (breaking → major, minor below 1.0; `feat` → minor; `fix`/`perf`/`revert` → patch; anything else, or only docs/`.github` files → no release; an untagged `VERSION` ships as is), builds with that version, then commits `chore(release): v<x.y.z>` as `github-actions[bot]`, tags `kiri-v<x.y.z>` and publishes the GitHub release (marked Latest) with `kiri-<x.y.z>-windows-x64.zip`, the MSI `kiri-<x.y.z>-x64.msi` and a `.sha256` for each. If `main` moves during a run, only the newer run releases. Do not bump versions or tag by hand for normal releases; to force a version, set it with `bun run version <x.y.z>` and push to `main`
- `bun run release <major|minor|patch|x.y.z> [--push]` — manual fallback: on `main` with a clean tree it sets the version, adds the changelog section, commits `chore(release): v<x.y.z>` and tags `kiri-v<x.y.z>`; pushing the tag makes `release.yml` publish that tag's release. Before/after releasing, follow `RELEASE_CHECKLIST.md`
- Builds: `.github/workflows/build.yml` runs `cargo fmt --check`, clippy, tests and a release build of the `native/` workspace on pushes to other branches and pull requests that touch those same paths and is called by `release.yml` for `main`; it uploads `kiri-<VERSION>-<sha>-windows-x64` (exe + `LICENSE`) as a 14-day artifact, then builds the MSI with WiX 5.0.2, runs `installer/test.ps1` on the runner and uploads `kiri-<VERSION>-<sha>-windows-x64-msi`. `ci.yml` (actionlint, version files, translations and script tests) runs only when `scripts/`, the catalogs, the version files or workflows change. When the native app starts embedding a new file from outside `native/`, add it to the `paths` of `build.yml` and `release.yml`

## Architecture

- `native/ARCHITECTURE.md` describes the crates, the UI layers and the development switches
- `kiri-logic` is pure logic, `kiri-platform` the Windows services (hooks, media, audio, AppBars, taskbar, settings IO, updater) and `kiri-app` the Rune UI

## Settings

- Stored in `%APPDATA%/com.unaimedina.kiri/settings.json` as a flat object of `kiri-`-prefixed keys; all values are strings (`"true"`/`"false"` for booleans). `SETTINGS.md` documents every key

## Localization

Whatever the user can read or a screen reader can say goes through the catalogs in `src/i18n/locales/`. Logs, identifiers, names that come from Windows or the user, and the website don't.

Writing a text:

- Add it to `en.json` in the same change as the code that shows it, under a key that says what it is for. Show it with `t!("area.key", name = value)`, or `i18n::t_count("area.key", count, &[])` when it depends on a number.
- The format is i18next JSON v4: nested keys, `{{name}}` for values, `_one` and `_other` for plurals. Keep to it; the app needs no other engine.
- One message is one whole sentence. Languages order words differently, so never build it from pieces.
- A text that comes to mean something else gets a new key, so that no old translation stays under it.

Translations:

- Only English has to be complete. The app shows English for whatever a language lacks, so leave the text out of the other catalogs instead of copying the English there, and don't invent translations that nobody will review.
- The user can change the language at any time: look the text up when drawing, never store it, and never decide anything by comparing a translated label. The language travels like any other setting.
- `kiri-app` (`src/i18n/mod.rs`) and `kiri-platform` (`src/i18n.rs`, for the tray menu) each list the languages. A new one goes in both.

Before finishing: `bun run i18n:reference`, `bun run i18n:check`, `bun run i18n:test` and the Rust gates. No check sees keys that are put together while running, so read those yourself. [`TRANSLATING.md`](TRANSLATING.md) is the guide for translators; keep it and the translation issue form in step with how this works.

## Commits and pushes

- Commit your work automatically, without being asked, as soon as a change is finished and its gates pass. One logical change per commit, on the current branch. If a gate fails, or can't run here, say so; don't commit code that fails.
- Never push until the user gives the order in that conversation. This covers branches, tags, `--push` in the release script and anything else that publishes, such as opening or merging a pull request. An order covers the commits that exist at that moment, not later ones. A push to `main` can publish a release.
- Stage only the files or hunks you changed, by path; never `git add -A`, `git add .` or `git commit -a`. Changes that were already there belong to the user: leave them uncommitted and mention them.
- From WSL, stage and commit with Git for Windows (`"/mnt/c/Program Files/Git/cmd/git.exe"`): it has the user's identity and turns the CRLF of the working tree into LF. WSL's own `git` has neither, and shows every file as modified. Check `git diff --cached --stat` before committing, so that no commit rewrites whole files.
- When you finish, say which commits are waiting to be pushed.

## Git identity

- Never override the Git author or committer identity. Every commit, amend, rebase, merge and squash uses the repository's configured identity. Do not pass `-c user.name` or `-c user.email`.
- Commit messages and pull request descriptions never carry AI attribution: no `Co-Authored-By` trailer for an assistant and no "Generated with" line.
- If a commit accidentally gets the wrong identity, stop and ask before rewriting any published branch or `main`.

## Orchestration

- **Orchestrator (you):** Claude Opus 5.6
- **Code / execution:** Claude Opus 5.6 / DeepSeek V4.1 Flash 1213 (in the Claude harness)
- **Review:** Claude Fable 5.2

Where the Subagents section below names a different model, harness or reviewer, this section wins.

## Subagents

Pick the cheapest model that can do the task well. Opus orchestrates: it splits the work, writes each brief and reviews every delegated diff before it is committed. In T3 Code, start OpenCode children with `delegate_task` (provider `opencode`) and Claude children with the native `Agent` tool.

| Tier | Model | Use it for |
| --- | --- | --- |
| Light | DeepSeek V4.1 Flash — `opencode-go/deepseek-v4.1-flash` (variant `low`/`high`) | Searching and reading code, summarizing files or logs, running the gates and reporting their output, mechanical edits (renames, formatting, moving code, adding `en.json` entries, updating docs such as `SETTINGS.md`), regenerating `docs/TRANSLATION_REFERENCE.md` |
| Medium | Qwen3.8 Flash — `opencode-go/qwen3.8-flash` (variant `medium`, `xhigh` for harder ones) | Well-specified changes inside one area: a `kiri-logic` function with its unit tests, scripts in `scripts/`, CI workflow edits, writing tests for existing behavior, a first-pass code review |
| Heavy | Opus — `claude-opus-5-5` | Orchestration and design across crates; Win32/`unsafe` code, AppBars, hiding/restoring the taskbar and any exit/restart path; Rune/UI architecture; the installer (`installer/kiri.wxs`), versioning and the release workflow; settings migration and `legacy.rs`; hard debugging; final review |

- A brief for a Light or Medium child names the exact files, the expected result and the gates it must pass; it never asks the child to decide architecture.
- Escalate one tier when a child fails the same task twice, the change turns out to touch a Heavy area, or the diff grows beyond the files in the brief.
- Children don't commit, push, bump versions or tag. Opus runs the gates on the final diff and commits it.

## Gotchas

- Names from before the rename (old config folders, the old settings key prefix, autostart value and agent hook paths) appear only in `native/crates/kiri-platform/src/legacy.rs`, which migrates them. Don't add new uses elsewhere
- While Kiri runs, the Windows taskbar is hidden and the screen edges are reserved with AppBars. Every way out of the program has to undo both; follow what Quit in the tray menu does. After a crash the watchdog does it, or the next start, which finds a marker file
- `windows` stays at 0.62. A Win32 function that the compiler can't find usually needs its feature in the list in `Cargo.toml`
- Commits follow conventional commits (`feat:`, `fix:`); `CHANGELOG.md` and release notes are generated from them; `chore`/`ci`/`docs`/`build`/`style`/`test` commits and commits touching only `docs/*`, `website/*`, `.github/*` or `*.md` are filtered out
