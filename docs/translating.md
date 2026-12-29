# Translating WikiCraft

The interface texts live in `web/src/locales/<code>.json`, one file per language. The English text
is the key, so a catalog is a plain map:

```json
{
  "Save": "Speichern",
  "Delete {name}?": "{name} löschen?",
  "{count} pages": { "one": "{count} Seite", "other": "{count} Seiten" }
}
```

- **Placeholders** in braces (`{name}`, `{date}`) are filled in by the app; keep them, in whatever
  order the language needs.
- **Plurals**: messages with `{count}` take an object with the language's plural categories
  (`zero`, `one`, `two`, `few`, `many`, `other`, as `Intl.PluralRules` names them; English and
  German need `one` and `other`, Turkish too (the text is the same in both), French `one`, `many`
  and `other`, Polish and Russian `one`, `few`, `many` and `other`).
- A text without a translation shows in English, so a catalog can be completed step by step.
- Search keywords (lower-case word lists such as `new add template`) work best with the English
  words kept after the translated ones.

The languages offered are listed in `web/src/i18n.ts` (`LANGUAGES`, with `rtl: true` for Arabic and
Hebrew, which turn the layout around) and on the server in `routes/branding.rs` (`LANGUAGES`).

German addresses readers as *du* in `de.json`, including when German is detected from the
browser or already saved as `de`. The optional *Deutsch (Sie)* (`de-x-sie.json`) overrides
only the messages that address readers differently. Add both versions when translating a new
message that addresses the reader. The formal variant shares the German date and number formats.

## Workflow

```sh
cd web
node scripts/i18n.mjs extract     # src/locales/messages.json: every text the interface uses
node scripts/i18n.mjs check de de-x-sie fr    # catalog coverage and placeholders, including German overrides
```

Code wraps interface text in `t()` (`import { t } from '../i18n'`): `t('Saved')`,
`t('Moved {title} to the trash', { title })`. Whole sentences make better translations than
pieces glued together, so pass names and numbers as placeholders instead of splitting a sentence
around them.

The catalogs also hold texts from the server, which `extract` finds in `crates/server/src`:

- **E-mails** (invitations, password resets, notification summaries, the admin test mail) call
  `tr(lang, "…", &[("name", …)])` or, with `{count}`, `tr_n(…)` (`crates/server/src/i18n.rs`). The
  server builds the catalogs into its binary, so a changed translation needs a new build. An e-mail
  is written in the recipient's own language, else the workspace's default language, else English
  (sign-up confirmations: the language of the browser that asked). A new language catalog must also
  be added to `CATALOGS` in `i18n.rs` for e-mails.
- **Error messages** written as a literal (`ApiError::bad("title is required")`,
  `ApiError::NotFound("page")` → `page not found`) are translated by the browser when it shows
  them. A message with values in it uses placeholders instead of `format!`:
  `ApiError::bad_t("{name} is longer than {max} characters", &[("name", &name), ("max", &max)])`
  (also `conflict_t`, `denied_t`). The response's `message` stays English for API clients and
  carries `template` and `vars` beside it, which the browser looks up in its catalog.

- **Exports** (PDF, Word, HTML) are written in the language of the person exporting (else the
  workspace's default): footers, "Last updated" lines, the PDF contents and cover, the static
  site's index, and the titles, column headings and empty notes of report tables (tasks, page
  properties, labels, decisions, attachments). Dates there use the language's month names
  (`i18n::date`) unless the workspace set a fixed date format.

Not translated yet: technical server messages that pass on another library's error (`multipart:
…`, `invalid JSON: …`, CQL syntax errors, web address checks).

## Localization rule: translate in context

**Before approving a translation, find where the message appears and read the complete
message as the user will see it.** Apply this rule to human and machine translations alike.

1. **Find every use.** From the repository root, run
   `rg -n -F 'Share “{title}”' web/src crates/server/src -g '!*.json'`.
   If punctuation or escaped quotes prevent a match, search for a distinctive fragment
   such as `HMAC of the body`. Check the surrounding code, including adjacent links,
   code snippets, names and dates. The extracted catalog lists unique keys without locations.
2. **Identify the UI role.** A button names an action, a status describes what is happening,
   and a confirmation asks a question. In Russian, the sharing dialog title is
   `Поделиться «{title}»`. The financial meaning of “share” (`акция`) would be misleading.
   The button `Use {browserZone}` offers a choice. The status `Uploading image…` reports progress.
3. **Check the whole sentence.** Substitute realistic values and read the result aloud.
   In the activity feed, `created` sits between a person's name and a linked page title.
   In `Updated {date} by`, the author's name follows the translated text. Check word order,
   agreement, spacing and punctuation. Choose wording that works when the person's gender
   is unknown. Preserve every condition, limit, privacy statement and consequence.
4. **Reuse keys when the meaning and grammar match.** Look for an existing message before
   adding one, including messages used in server e-mails. If two uses need different
   translations, add a context note such as `Open [[task filter]]`. Keep the note in the
   key only. Use consistent terms for distinct actions such as following an author and
   watching a page.
5. **Protect dynamic values and technical examples.** Keep every placeholder, including
   repeated occurrences, in each plural form. Preserve identifiers, commands, header names,
   regex operators and units. For example, keep the leading `^` in `^Appendix` when translating
   the example heading. Check that file sizes still mean megabytes (`МБ` in Russian).

Before submitting, run the workflow above and `npm run build` from `web`. Compare the full
placeholder list in each translation with its key. The current checker can pass a message
that retains only one of several placeholders. Preview the affected screens, e-mails or
exports in the target language. Exercise each plural category and relevant edge cases
(for Russian, try 0, 1, 2, 5, 11, 14, 21, 22 and 25). Check for hard-coded English,
clipped labels and missing text even when coverage is 100%.
