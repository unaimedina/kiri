# Release checklist

Kiri versions follow SemVer from `0.1.0`; the root `VERSION` file is the source
of truth and releases are tagged `kiri-v<version>` (the old `v3.x` tags
are not Kiri releases). Updates are served from the GitHub releases of
`unaimedina/kiri`: the app reads the releases API, picks the newest
`kiri-v*` release that has its package and that package's `.sha256`, verifies
the download and installs it (`native/crates/kiri-platform/src/updater.rs`): a
portable copy replaces its own `kiri.exe` from the zip, an MSI install runs the
release's MSI.

Releases are automatic. Every push to `main` runs the Release workflow
(`.github/workflows/release.yml`): it tests and builds the native app and, when
the conventional commits since the last `kiri-v*` tag call for it (`feat` →
minor, `fix`/`perf`/`revert` → patch, breaking → major, or minor below 1.0),
commits `chore(release): vX.Y.Z`, tags `kiri-vX.Y.Z` and publishes the GitHub
release with `kiri-X.Y.Z-windows-x64.zip`, the MSI installer
`kiri-X.Y.Z-x64.msi` and a `.sha256` for each, marked as the latest release.
Nobody runs release commands or pushes tags.

What lands on `main` ships, so the checks happen before merging.

## 1. Before merging to `main`

- [ ] CI and Build green on the branch or pull request, and the `native/` checks pass locally.
- [ ] Commit subjects are conventional and user-facing: they become the
      release notes. `bun run next-version` shows the version `main` would
      release and `bun run changelog` what it would list.
- [ ] `bun run version --check` passes. To ship a specific version (for
      example 1.0.0), set it with `bun run version <x.y.z>` in the change;
      an untagged `VERSION` is released as is.
- [ ] In `native/`: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`.
- [ ] The Build workflow's MSI steps passed (build, ICE validation, and
      `installer/test.ps1`: quiet install, upgrade, refused downgrade and
      uninstall while `kiri.exe` runs). Changes to `installer/kiri.wxs` keep
      the `UpgradeCode` and the component GUIDs (see the comments there).
- [ ] Run the native app (`cargo run -p kiri-app`) and exercise what the change touches. Always cover:
  - [ ] notch modes (fixed / smart / peek) and hover expansion
  - [ ] dock modes, pinned apps, Start menu
  - [ ] volume/brightness overlays and per-app mixer
  - [ ] tray → Quit restores the native taskbar (and no crash flag is left behind)
  - [ ] taskbar crash recovery, when the change touches the lifecycle, the
        taskbar, AppBars or the updater (run a release or installed `kiri.exe`,
        not a `KIRI_INSTANCE` dev instance, which never hides the taskbar).
        While Kiri runs, Task Manager → Details shows a second `kiri.exe`
        with no window (the watchdog, `--taskbar-watchdog`); it is not under
        Kiri in the Processes tab and is not a child of Kiri's process.
        Within a few seconds of each kill below the taskbar is back on every
        monitor with the user's own auto-hide setting, the Win key opens the
        native Start menu, the volume flyout shows, the watchdog has exited and
        `%APPDATA%\com.unaimedina.kiri\taskbar_hidden.flag` is gone:
    - [ ] Task Manager → Processes → Kiri → End task
    - [ ] Task Manager → Details → `kiri.exe` (the one with windows) → End process tree
    - [ ] a crash: `taskkill /F /PID <kiri pid>` (same path as a crash that
          skips the panic hook)
    - [ ] the watchdog itself killed first, then Kiri: the taskbar stays
          hidden until the next Kiri start, which restores it at once (an
          Explorer restart alone shows it again, but auto-hidden)
    - [ ] tray → Quit and an update restart: the watchdog exits at once and
          the taskbar is not flashed back over the new Kiri

## 2. Watch the release

- [ ] Watch the Release workflow to completion; do not walk away from a red
      run. Its summary shows the release plan. A run that finds `main` moved
      stops without publishing; the newer push's run releases instead.
- [ ] The release has `kiri-X.Y.Z-windows-x64.zip`, `kiri-X.Y.Z-x64.msi`
      and a `.sha256` for each, and its notes match the new `CHANGELOG.md`
      section.
- [ ] Download the zip, check it against the `.sha256`, run `kiri.exe` and
      confirm Settings → About shows the new version.
- [ ] **N‑1 update smoke test**: run the previous release's `kiri.exe`, click
      Settings → About → Check for updates. It must find the new version;
      installing it must restart Kiri into it (About shows the new version,
      the taskbar comes back during the restart and no `kiri.exe.old` is left
      next to the exe afterwards). Auto-install waits ~24 h by design
      (`MIN_AUTO_INSTALL_AGE_SECS`), but the badge must appear immediately.
- [ ] **MSI install**: on a test account or VM, run `kiri-X.Y.Z-x64.msi`.
      Windows SmartScreen warns because the MSI is not code-signed (More info →
      Run anyway). No admin prompt; Kiri lands in
      `%LOCALAPPDATA%\Programs\Kiri`, the Start menu has Kiri with its icon,
      "Launch Kiri" on the last page starts it, and Settings → Apps lists Kiri
      by Unai Medina with the new version.
- [ ] **MSI update**: with the previous release's MSI installed and running,
      Settings → About → Check for updates → install. Kiri quits (taskbar
      back), a small Windows Installer progress window runs, Kiri starts again
      on the new version and Settings → Apps shows one Kiri with the new
      version.
- [ ] **MSI uninstall** while Kiri runs (Settings → Apps → Kiri → Uninstall):
      Kiri quits, the taskbar comes back, the install folder and the Start
      menu entry are gone, "Start with Windows" no longer starts anything, and
      `%APPDATA%\com.unaimedina.kiri` (settings) is still there.
- [ ] A failed publish can be re-run from the Actions tab; it reuses the tag
      if the push already happened.

### Manual fallback

`bun run release <patch|minor|major|x.y.z>` (on `main`, clean tree) still syncs
every version file, adds the `CHANGELOG.md` section, commits
`chore(release): vX.Y.Z` and tags `kiri-vX.Y.Z` locally. Push with
`git push origin main kiri-vX.Y.Z` (or pass `--push`); the tag push makes the
Release workflow build and publish that tag.

## 3. If something is broken

- [ ] Fix forward: merge a `fix:` commit and the Release workflow publishes a
      patch release.
- [ ] Rollback lever: below 1.0 the app also follows prereleases, so delete
      the bad release (or turn it back into a draft) and update checks fall
      back to the previous one. From 1.0 on,
      marking it **pre-release** is enough: stable installs ignore
      prereleases. Installs that already took it get the fix-forward release.
- [ ] The 24 h age gate before auto-install gives a window to pull a bad
      release before it rolls out widely.
- [ ] Reach users through a pinned issue, because a broken updater is exactly
      what they cannot use.
