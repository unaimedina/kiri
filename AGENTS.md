# AGENTS.md

Windows-only desktop shell: replaces the native Windows taskbar (dock) and adds a notch/island UI and a Start menu. The real app is the Rust workspace in `native/`, with its UI on Rune (crates `kiri-app`, `kiri-platform`, `kiri-logic`; see `native/ARCHITECTURE.md`). The legacy Tauri v2 app (`src-tauri/` + the React 19/TypeScript frontend in `src/` and the root `*.html`) is still in the repository; the native app embeds files from `src/i18n/locales/`, `public/`, `src-tauri/icons/32x32.png` and `integrations/`, so those stay even if the legacy app goes. Bun is the package manager. CI runs on `windows-latest`.

## Commands

Run from the repo root unless noted. Bun 1.4.0; Rust 1.100.0 for `native/` (`native/rust-toolchain.toml`) and 1.95.0 for `src-tauri/` (`rust-toolchain.toml`).

- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo test --workspace --locked` in `native/` — the native app's gates (run by `build.yml`). `cargo run -p kiri-app` runs it; `KIRI_INSTANCE=dev` gives a shell-only instance beside an installed Kiri

- `bun run installer` — builds the MSI installer (`installer/build.ps1`: `native/target/release/kiri.exe` → `native/target/installer/kiri-<VERSION>-x64.msi` + `.sha256`, ICE-validated). Needs the pinned WiX v5 CLI: `dotnet tool install --global wix --version 5.0.2` and `wix extension add -g WixToolset.UI.wixext/5.0.2 WixToolset.Util.wixext/5.0.2`; build the exe first (`cargo build --release` in `native/`). `installer/test.ps1` installs, upgrades and uninstalls it for the current user (CI only; it refuses to run elsewhere without `-Force`). Never change the `UpgradeCode` or the component GUIDs in `installer/kiri.wxs`. The MSI is not code-signed
- `bun install` — deps (CI uses `bun install --frozen-lockfile`; never create a root `package-lock.json`)
- `bun run tauri dev` — full dev loop. Vite is on strict port 1420; do not start `bun run dev` separately
- `bun run build` — `tsc && vite build`; this is the frontend typecheck. `strict` + `noUnusedLocals`/`noUnusedParameters` fail the build. There is no root lint script. `bun test scripts/` runs the legacy frontend's unit tests (not run by CI)
- `bun run i18n:check` — validates `src/i18n/locales/*.json` and every literal `t("...")` key used in `src/`. Missing translations are warnings with a coverage report (English fallback); invalid keys/placeholders/empty values fail
- `bun run i18n:reference` — regenerate `docs/TRANSLATION_REFERENCE.md` after changing English messages; commit the generated file. CI checks it with `bun run i18n:reference --check`
- `bun run i18n:test` — localization fallback, interpolation, plural, and catalog validation tests; runs in CI
- `cargo fmt --check`, `cargo check --locked`, `cargo clippy --locked --all-targets -- -D warnings`, and `cargo test --locked` in `src-tauri` — CI's Rust gates; warnings fail the build
- `cargo test --locked` in `src-tauri` — pure-function unit tests. Runs fast on Windows and runs in CI
- Versioning: Kiri uses SemVer from `0.1.0` (older `v3.x` tags are history, not Kiri releases). The root `VERSION` file is the single source of truth; `package.json`, `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`, `native/Cargo.toml` (workspace) and both `Cargo.lock` files are synced from it. Never edit those version fields by hand
- `bun run version [major|minor|patch|x.y.z]` — prints, bumps or sets the version and syncs every file (`bump` is an alias). `bun run version --check` fails if any file disagrees with `VERSION` (runs in CI); `--sync` rewrites them from `VERSION`
- `bun run changelog` — prints unreleased changes since the last `kiri-v*` tag from conventional commits; `--release <x.y.z>` adds that section to `CHANGELOG.md` (an existing section is kept), `--print <x.y.z>` prints it (used for the GitHub release notes)
- Releases are automatic: `.github/workflows/release.yml` runs on pushes to `main` that change what the native app is built from (its `paths` list: `native/`, `installer/`, the embedded files, `VERSION`…); docs, website and legacy-frontend pushes start nothing and are counted by the next run. It tests the release scripts, runs `scripts/next-version.mjs` (`bun run next-version`) on the conventional commits since the last `kiri-v*` tag (breaking → major, minor below 1.0; `feat` → minor; `fix`/`perf`/`revert` → patch; anything else, or only docs/`.github` files → no release; an untagged `VERSION` ships as is), builds with that version, then commits `chore(release): v<x.y.z>` as `github-actions[bot]`, tags `kiri-v<x.y.z>` and publishes the GitHub release (marked Latest) with `kiri-<x.y.z>-windows-x64.zip`, the MSI `kiri-<x.y.z>-x64.msi` and a `.sha256` for each. If `main` moves during a run, only the newer run releases. Do not bump versions or tag by hand for normal releases; to force a version, set it with `bun run version <x.y.z>` and push to `main`
- `bun run release <major|minor|patch|x.y.z> [--push]` — manual fallback: on `main` with a clean tree it sets the version, adds the changelog section, commits `chore(release): v<x.y.z>` and tags `kiri-v<x.y.z>`; pushing the tag makes `release.yml` publish that tag's release. Before/after releasing, follow `RELEASE_CHECKLIST.md`
- Builds: `.github/workflows/build.yml` runs `cargo fmt --check`, clippy, tests and a release build of the `native/` workspace on pushes to other branches and pull requests that touch those same paths and is called by `release.yml` for `main`; it uploads `kiri-<VERSION>-<sha>-windows-x64` (exe + `LICENSE`) as a 14-day artifact, then builds the MSI with WiX 5.0.2, runs `installer/test.ps1` on the runner and uploads `kiri-<VERSION>-<sha>-windows-x64-msi`. `ci.yml` (actionlint and the legacy Tauri app) runs only when the legacy app, `scripts/`, the version files or workflows change. `legacy-installers.yml` builds the legacy Tauri installers only when run by hand on a `kiri-v*` tag. When the native app starts embedding a new file from outside `native/`, add it to the `paths` of `build.yml` and `release.yml`

## Architecture

- Four webview windows, each a separate Vite/HTML entry: `main` = notch (`index.html` → `src/main.tsx` → `src/App.tsx`), `dock` (`dock.html` → `src/Dock.tsx`), `overlay` (`overlay.html` → `src/Overlay.tsx`), `settings` (`settings.html` → `src/Settings.tsx`). Adding or renaming a window means editing `src-tauri/tauri.conf.json`, `vite.config.ts` inputs, the HTML file, and `src-tauri/capabilities/default.json`
- Rust entrypoint is `src-tauri/src/main.rs`; `lib.rs` is an empty stub. Every `#[tauri::command]` must be registered in the `generate_handler!` list in `main.rs`
- `commands.rs` = IPC surface; `services.rs` = long-lived Win32 hooks/workers (keyboard hook, thumbnail capture, audio visualizer, AppBar registration); `utils.rs` = settings cache and file IO; `state.rs`/`types.rs` = shared statics/types
- Backend→frontend events use `app.emit`: `settings-changed`, `settings-external-changed`, `media-update`, `volume-change`, `brightness-change`, `dock-overlap`, `notch-overlap`, `windows-changed`, `update-available`, `auto-update-status`. Listen via `@tauri-apps/api/event`

## Settings

- Stored in `%APPDATA%/com.unaimedina.kiri/settings.json` as a flat object of `kiri-`-prefixed keys; all values are strings (`"true"`/`"false"` for booleans). `SETTINGS.md` documents every key
- UI write path: set `localStorage`, then `invoke("save_setting")` → backend caches it and emits `settings-changed`. External file edits are watched and emitted as `settings-external-changed`
- `src/hooks/useSettingsSync.ts` is the single sync hook for both events and normalizes string booleans/numbers
- The CSP in `tauri.conf.json` allow-lists network origins (weather APIs only); add new origins there. New Tauri plugins also need permissions in `capabilities/default.json`

## Localization

- Every feature or fix that adds or changes app-facing text must include the English entries in `src/i18n/locales/en.json` and use the helpers in `src/i18n`. This includes settings labels/descriptions, menus, onboarding, dialogs, notices, tooltips, placeholders, and accessibility labels. Do not hardcode new English UI text. Logs, internal identifiers, and names/content supplied by Windows or the user are not translations. The website is separate from the app catalogs.
- Keep standard i18next JSON v4: nested message keys, `{{name}}` placeholders, and plural keys such as `message_one` / `message_other`. Use `t("semantic.key", { name })` or `tCount("semantic.message", count)`. Translate complete messages rather than concatenated sentence fragments. Do not introduce a custom catalog format or plural/interpolation engine.
- English is the complete source of truth. Other language files may be partial; missing or invalid messages must safely fall back to English, including plurals. Do not require every language to be updated for a new feature, copy untranslated English into target catalogs, or generate unreviewed translations to fill coverage. When English meaning changes, use a new semantic key or explicitly request review of existing translations.
- Components that render localized text must call `useTranslation()` to update on language changes. Include the locale in memo dependencies when caching localized output. Use stable identifiers for program behavior, never displayed/translated labels. Keep language persistence and cross-window updates on the existing settings sync path.
- Native tray messages use the same bundled catalogs through `src-tauri/src/i18n.rs`. When adding a language, register it in `src/i18n/runtime.ts` and the native catalog list; see `TRANSLATING.md` for the workflow and layout limitations.
- After changing English, run `bun run i18n:reference` and include its output. Before finishing localization-related work, run `bun run i18n:check`, `bun run i18n:reference --check`, `bun run i18n:test`, and `bun run build`, plus appropriate Rust gates for native changes. Review dynamic translation keys manually; literal-key checks do not establish complete UI coverage.
- Contributor instructions live in `TRANSLATING.md`. Issue contributors use the generated English phrase reference; browser contributors use GitHub's normal fork-and-PR flow. Keep these instructions and the translation issue form aligned with the implementation.

## Git identity

- Never override the Git author or committer identity. Every commit, amend, rebase, merge and squash uses the repository's configured identity. Do not pass `-c user.name` or `-c user.email`.
- Commit messages and pull request descriptions never carry AI attribution: no `Co-Authored-By` trailer for an assistant and no "Generated with" line.
- If a commit accidentally gets the wrong identity, stop and ask before rewriting any published branch or `main`.

## Subagents

Pick the cheapest model that can do the task well. Opus orchestrates: it splits the work, writes each brief and reviews every delegated diff before it is committed. In T3 Code, start OpenCode children with `delegate_task` (provider `opencode`) and Claude children with the native `Agent` tool.

| Tier | Model | Use it for |
| --- | --- | --- |
| Light | DeepSeek V4.1 Flash — `opencode-go/deepseek-v4.1-flash` (variant `low`/`high`) | Searching and reading code, summarizing files or logs, running the gates and reporting their output, mechanical edits (renames, formatting, moving code, adding `en.json` entries, updating docs such as `SETTINGS.md`), regenerating `docs/TRANSLATION_REFERENCE.md` |
| Medium | Qwen3.8 Flash — `opencode-go/qwen3.8-flash` (variant `medium`, `xhigh` for harder ones) | Well-specified changes inside one area: a React/TypeScript component, a `kiri-logic` function with its unit tests, scripts in `scripts/`, CI workflow edits, writing tests for existing behavior, a first-pass code review |
| Heavy | Opus — `claude-opus-5-5` | Orchestration and design across crates; Win32/`unsafe` code, AppBars, hiding/restoring the taskbar and any exit/restart path; Rune/UI architecture; the installer (`installer/kiri.wxs`), versioning and the release workflow; settings migration and `legacy.rs`; hard debugging; final review |

- A brief for a Light or Medium child names the exact files, the expected result and the gates it must pass; it never asks the child to decide architecture.
- Escalate one tier when a child fails the same task twice, the change turns out to touch a Heavy area, or the diff grows beyond the files in the brief.
- Children don't commit, push, bump versions or tag. Opus runs the gates on the final diff and commits it.

## Gotchas

- Names from before the rename (old config folders, the old settings key prefix, autostart value and agent hook paths) appear only in `native/crates/kiri-platform/src/legacy.rs` and `src-tauri/src/legacy.rs`, which migrate them. Don't add new uses elsewhere
- The app hides the native Windows taskbar and registers AppBars while running. Any new exit/restart path must restore the taskbar and unregister AppBars, like the tray menu in `main.rs` does. A marker file restores it after a crash
- The `windows` crate is pinned to 0.62 with an explicit feature list in `Cargo.toml`; add features there when using new Win32 APIs
- Commits follow conventional commits (`feat:`, `fix:`); `CHANGELOG.md` and release notes are generated from them; `chore`/`ci`/`docs`/`build`/`style`/`test` commits and commits touching only `docs/*`, `website/*`, `.github/*` or `*.md` are filtered out
