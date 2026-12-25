# Contributing

Thanks for taking an interest. Bug reports, translations and code all help.

- **Something is broken, or you have an idea:** [open an issue](https://github.com/unaimedina/kiri/issues/new/choose).
- **You speak another language:** see [TRANSLATING.md](TRANSLATING.md). It needs no tools.
- **It is about security:** see [SECURITY.md](SECURITY.md) and keep it private.
- **You want to write code:** read on.

## Before you start

Small fixes can go straight to a pull request. For a new feature, a change of design or anything in the list below, ask in an issue first:

- hiding and restoring the Windows taskbar
- keyboard and mouse hooks
- the installer and the updater

A mistake there can leave people without a taskbar or a keyboard. Reviews are done by one person, so small pull requests with a single purpose get in sooner.

## Building

You need Windows 10 or 11, [Rust](https://rustup.rs/) (`rustup` picks the version by itself) and the C++ build tools of Visual Studio. [Bun](https://bun.sh/) is only for the scripts.

```powershell
cd native
$env:KIRI_INSTANCE = "dev"   # runs beside an installed Kiri without touching the taskbar
cargo run -p kiri-app
```

[native/ARCHITECTURE.md](native/ARCHITECTURE.md) tells what lives where, and [SETTINGS.md](SETTINGS.md) lists the settings.

## Checks

In `native/`:

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

If you changed text, also in the main folder:

```powershell
bun install --frozen-lockfile
bun run i18n:reference
bun run i18n:check
bun run i18n:test
```

New text goes in `src/i18n/locales/en.json`. Other languages can wait: English is shown meanwhile.

## Commits and pull requests

- Write commits as [Conventional Commits](https://www.conventionalcommits.org/) (`fix: ...`, `feat: ...`). The version and the release notes come from them, so don't change either by hand.
- Say what you tried and what you couldn't. A laptop, a second monitor and Windows 10 are the usual gaps.
- Only send code that you wrote, or whose licence allows it here, and say where it comes from.
- Tools that write code are fine if you understand and tested the result.

## Licence

Your contribution is published under the licence of the project, in [LICENSE](LICENSE).
