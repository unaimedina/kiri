# Translating Kiri

Any number of phrases helps, even one correction. Whatever has no translation is shown in English.

## The easy way: an issue

1. Open the [list of English phrases](docs/TRANSLATION_REFERENCE.md) and choose some.
2. Fill in the [translation form](https://github.com/unaimedina/kiri/issues/new?template=translation.yml), one phrase per line: `English = yours`.

The rest is done for you, and you get the credit.

## In the browser: the language file

Each language is a file in [`src/i18n/locales`](src/i18n/locales): `es.json`, `fr.json`, `it.json`, `pt-BR.json`, `pt-PT.json` and `ru.json`. `en.json` is the original.

1. Open the file on GitHub and press the pencil. GitHub makes a copy of the project for you.
2. Change only the text on the right of each colon. Keep the quotes and commas.
3. To add a missing phrase, copy its line from `en.json` into the same group and translate it.
4. Save and open the pull request. An automatic check points out mistakes.

## What to keep in mind

- **`{{name}}` is filled in by Kiri.** Leave it exactly as it is, but put it wherever your language needs it.
- **Plurals.** Keys that end in `_one` and `_other` are two forms of one phrase. Some languages have more: Russian also uses `_few` and `_many`. Write the ones your language has.
- **Names stay:** Kiri, Windows, Bluetooth, Wi-Fi.
- **Use the words Windows uses** in your language for things such as the taskbar.
- **Be brief.** Buttons, tiles and the notch have little room.
- **Talk to the user the way Windows does** in your language, and stay consistent with the phrases already there.
- Don't leave copies of the English text to fill gaps. A missing phrase is better, since Kiri knows it is missing.

Right-to-left languages can be translated, but the windows don't mirror themselves yet.

## Seeing it in Kiri

With the tools in [CONTRIBUTING.md](CONTRIBUTING.md), start Kiri and choose the language in Settings > General. Look for cut text in the settings, the notch and the menus.

## For developers

- `en.json` has every message. The others may have fewer.
- The files follow [i18next JSON v4](https://www.i18next.com/misc/json-format).
- When the meaning of an English message changes, give it a new key. Otherwise old translations would say something else.
- `bun run i18n:check` finds wrong keys, placeholders and empty texts, and tells how complete each language is. `bun run i18n:reference` writes the list of phrases again.
- To add a language, create its file and register it in [`kiri-app`](native/crates/kiri-app/src/i18n/mod.rs) and [`kiri-platform`](native/crates/kiri-platform/src/i18n.rs).
