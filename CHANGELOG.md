# Changelog

All notable changes to Kiri. Versions follow [Semantic Versioning](https://semver.org/)
and are tagged `kiri-v<version>`. Kiri stays below 1.0 while the native rewrite matures.

New sections are generated from conventional commits with `bun run changelog --release <x.y.z>`
(`bun run release` does this for you) and can be edited by hand before tagging.

## 0.1.0 - 2026-12-18

First Kiri version. Kiri starts from the Bloom codebase (last Bloom version: 3.11.0) and
restarts its version numbers at 0.1.0. The shell runs on the native GPUI app in `native/`.

### Features

- Rebrand from Bloom to Kiri: new name and rewritten UI copy in every catalog, a new
  mark (a small mist cloud) and regenerated app icons, used in onboarding, the splash,
  About and the Start button.
- New visual language shared by every surface: design tokens, a common material, glyphs
  and calmer motion. The shell surfaces are quieter overall.
- The notch is now a tab hanging from the top edge, and its panels use Kiri's controls and
  type. It stays neutral behind album art.
- The dock is now a tab rising from the bottom edge; the volume and brightness HUDs are
  tabs on the side edges.
- The Start menu uses Kiri's radii, material and rise animation. All apps gains filters
  and an A-Z index.
- New background apps panel in the notch.
- Redesigned Settings window with flatter shared controls, a sidebar with search and a
  breadcrumb, and logo and previews that match the rest of the shell.
- Onboarding and the splash use Kiri's material, logo and controls; the splash animates
  the mark's tabs.
- The timer's large figures use Segoe UI Variable Display.

- Every Bloom name is now Kiri's: settings live in `%APPDATA%\com.unaimedina.kiri` with
  `kiri-` keys, the binaries are `kiri.exe`, and autostart registers as `Kiri`. On first
  start Kiri copies the newest of `%APPDATA%\com.unaimedina.bloom`, `com.sehaz.bloom` or
  `bloom` (settings, pins, custom icons, shelf, onboarding and agent files) without
  changing it, renames `bloom-` keys to `kiri-`, still imports Bloom exports and moves
  agent hooks installed by Bloom over. Turn on Start with Windows once more to replace
  Bloom's autostart entry.

### Fixes

- The Start menu opens on a single Win press and receives keyboard focus, not just
  activation.
- The notch stays open while the cursor is still over it.
- Background apps in the notch open their app when clicked.
- The Settings close button is clickable again.
- Settings spacing sits on the 4 px grid throughout.
- Strings that were still hardcoded are now localized.
