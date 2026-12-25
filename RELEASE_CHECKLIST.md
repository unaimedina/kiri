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
- [ ] `bun run third-party --check` passes, if `native/Cargo.lock` changed.
- [ ] Use the change in the running app (`cargo run -p kiri-app`), and then, whatever it was:
  - [ ] put the dock and the notch in each of their modes, and open the notch
  - [ ] open an app from a pin and another from the Start menu
  - [ ] change the volume of the PC and of one app, and the brightness
  - [ ] quit from the tray: the Windows taskbar is back, and
        `%APPDATA%\com.unaimedina.kiri` has no `taskbar_hidden.flag`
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

- [ ] Stay until the Release workflow ends, and deal with a failure at once.
      Its summary shows the release plan. A run that finds `main` moved
      stops without publishing; the newer push's run releases instead.
- [ ] The release has `kiri-X.Y.Z-windows-x64.zip`, `kiri-X.Y.Z-x64.msi`
      and a `.sha256` for each, and its notes match the new `CHANGELOG.md`
      section.
- [ ] The zip matches its `.sha256`, and the `kiri.exe` in it says the new
      version in Settings → About.
- [ ] **Update from the version before**: start the previous `kiri.exe` and use
      Settings → About → Check for updates. It offers the new version. Install
      it: Kiri restarts as that version, the Windows taskbar shows in between,
      and no `kiri.exe.old` stays in the folder. By itself Kiri waits about a
      day before installing (`MIN_AUTO_INSTALL_AGE_SECS`), but it must tell the
      user straight away.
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

- [ ] The usual way out is another release: merge a `fix:` commit and the
      Release workflow publishes a patch.
- [ ] Meanwhile, stop the bad one. Automatic updates wait a day, so most people
      don't have it yet. Below 1.0, delete the release or make it a draft: Kiri
      also follows prereleases there. From 1.0 on, marking it as a
      **pre-release** is enough. Checks then find the previous version; whoever
      has the bad one gets the patch.
- [ ] If the updater itself is broken, no release reaches the people who have
      it: pin an issue that says how to update by hand.
