# Licences in this repository

Kiri is licensed under the MIT License (see `LICENSE`), except for the files below.

## Files under GPL-3.0

Kiri started from [Bloom](https://github.com/little-systems/bloom), which is licensed under the GNU General Public License, version 3. Its code has been rewritten for Kiri, but these files still contain work by Bloom's authors and translators. They stay under GPL-3.0 (see `LICENSES/GPL-3.0.txt`) until they are replaced:

- `src/i18n/locales/`: the texts of the app and their translations
- `docs/TRANSLATION_REFERENCE.md`, which is generated from them
- `scripts/i18n-reference.ts`: its table of section names
- `SETTINGS.md`, `TRAY_INTEGRATION.md`, `docs/ONBOARDING.md` and `docs/TRAY_TESTING.md`

`kiri.exe` includes the texts in `src/i18n/locales/`. While it does, the built program and its installer as a whole are distributed under GPL-3.0. The source of each release is at <https://github.com/unaimedina/kiri> under its tag.

## Earlier versions

Kiri 1.1.2 and every version before it are licensed under GPL-3.0 and contain code by Bloom's authors.

## Trademarks

The Windows logo (`public/windows-11.png` and `native/crates/kiri-app/assets/start-icons/windows-11.png`) belongs to Microsoft and is not covered by the MIT License.
