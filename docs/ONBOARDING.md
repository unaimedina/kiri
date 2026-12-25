# First-run setup

A short guide that introduces the notch and dock and asks for a few preferences.

## When it appears

Kiri keeps `{"completed": …}` in `%APPDATA%\com.unaimedina.kiri\onboarding.json`. When that file is missing at startup, Kiri creates it:

- no `settings.json`: a fresh install, so `completed` is `false`;
- a `settings.json`: an existing user, so `completed` is `true` and the setup is skipped.

An unreadable file counts as completed.

While `completed` is `false`, the setup opens at startup, after the startup animation and only if nothing else has the screen.

It is a 500×400 card on the notch's monitor, scaled by `kiri-scale` and shrunk to fit the screen.

## Pages

| # | Title | Content |
| --- | --- | --- |
| 1 | Hello, this is Kiri | Cover |
| 2 | First, the basics | Appearance (Dark, Light, Windows accent, and the current custom theme if there is one), start with Windows, automatic updates |
| 3 | Your apps live down here | What the dock does and how to use it |
| 4 | When should the Dock show? | Choose the dock mode: Fixed, Smart or Peek |
| 5 | Something new at the top | How to open and use the notch |
| 6 | And the Island? | Choose the notch mode |
| 7 | Already set up | Where to find Settings, the volume and brightness sliders, and what happens on quitting |

Pages 3 and 5 bring out the dock and the notch, even if their mode hides them.

The footer has a page counter, Back, Skip and the main button. Enter advances and Escape dismisses. The buttons are disabled while something is loading or saving.

## What it saves

Each choice is saved as soon as you make it, not at the end. The controls start from the current settings.

| Choice | Saved as |
| --- | --- |
| Notch mode | `kiri-notch-mode` |
| Dock mode | `kiri-dock-mode` |
| Appearance | `kiri-theme-mode`; the Windows accent option also writes `kiri-theme-saturation` and `kiri-theme-brightness` |
| Start with Windows | The Windows `Run` registry key, not a setting |
| Automatic updates | `kiri-auto-update` |

The keys are described in [SETTINGS.md](../SETTINGS.md).

Get started, Skip, the close button and Escape set `completed` to `true`. Closing the window any other way, such as Alt+F4, leaves it `false`, so the setup returns at the next start.

While it is open, updates are not installed automatically and no update card is shown.

## Running it again

Open Settings → General → App and press **Open setup** in the "Setup guide" row. This doesn't reset `completed`. It is refused during the startup or update animation, or after a failed settings save.

To test the real first run, quit Kiri and write `{"completed": false}` to `onboarding.json`. Deleting the file is not enough if `settings.json` exists.

## Working on it

| Path (under `native/crates/`) | Contents |
| --- | --- |
| `kiri-app/src/onboarding/` | Window, pages (`steps.rs`), view and actions |
| `kiri-logic/src/onboarding_state.rs` | State logic |
| `kiri-platform/src/onboarding.rs` | `onboarding.json` |

Texts are `ui.onboarding.*` entries in `src/i18n/locales/en.json`; see [TRANSLATING.md](../TRANSLATING.md).

[Development switches](../native/ARCHITECTURE.md), run from `native/`:

- `KIRI_INSTANCE=dev` starts a shell-only instance beside an installed Kiri. Signalling the event `KiriOnboarding-dev` opens the setup. Nothing is saved: choices change only the settings in memory, autostart is left alone and completion is not recorded.
- With `KIRI_INSTANCE`, `KIRI_OVERLAY_DEMO=onboarding` also opens the setup at startup.
- `KIRI_SETTINGS_PREVIEW=1` renders a single setup step or Settings tab, in debug builds.

Run the tests with `cargo test --workspace --locked`.
