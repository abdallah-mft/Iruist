Translations shared by the PC app and the phone app.

- `keys.json` lists every English text the apps translate.
- `lang/<code>.json` maps English text to the translation. A missing entry
  shows the English text, so a partial file still works.
- `{0}`, `{1}` are filled in by the app; keep them. Keep any `<b>`, `<span>`
  markup exactly as in the English text.
- Numbers stay in Western digits in every language, so codes and addresses
  read the same everywhere.

The first versions were written without native speakers. Corrections are
welcome: open an issue or a pull request that edits the file for your language.
