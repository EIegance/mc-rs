## D-pending: SET-6b - the Server Manager's extension config editor: one schema in `mc-settings`, one page per parameter file

What: the Server Manager's Extensions tab has a page picker: "Switches" (the SET-6 registry rows, remote access, world spawn, manager settings, as before)
and one page per extension parameter file in the server folder. Pages: Enchanting Rework (`enchanting-rework.properties`, always listed; a file that
is not there yet shows the defaults and Save creates it), Dynamic Mob Difficulty (`mob-difficulty.properties`, listed when the file exists), and every other
commented `*.properties` file (title from the file name). A page has a control per key (check box, number box clamped to the range, drop-down, a
check-box set for a comma list, text), a hover tooltip (the key's comment, then its default), sections that fold, a search box (key, section, comment),
a note per value (default + Reset, or what is out of range), Save / Revert / Defaults, and "Other keys in the file". Save refuses while any value is
outside its range or breaks a cross-field rule (the server refuses to start on the same values) and writes the file in place: comments, blank lines,
unknown keys and the spelling of every unchanged line stay byte for byte; a key not in the file is appended with its comment.

Where the knowledge lives: `mc-settings` (no dependencies, so the manager stays light and the server can use it too):
- `ext.rs`: `ExtKey` (section, kind, default, comment lines; the first is the tooltip), `ExtKind` (Bool, Int, Float with an exclusive minimum, Choice, Set,
  Text) with `check`, `ExtDoc` (the line-preserving editor), `default_text`, and `parse_commented`, the generic reader: sections from `# ---- Name ----`
  lines, the comment block above a key as its tooltip, the kind from the value and from `A to B` / `One of: a, b` / `Comma-separated: a, b` in the comment.
- `ext_ench.rs`: the 111 enchanting keys with their explanations, ranges and defaults, and the cross-field rules.
- `ext_files.rs`: the known files (title, the `server.properties` key that turns it on, schema or none).
`enchanting-rework.properties` is now written with the header, a `# ---- Section ----` line per section and the explanation above every key (the
format DMD-1 uses for `mob-difficulty.properties`); `ench_config_file.rs` builds the first-start text and appends missing keys (with their comments) from the
schema. Old files keep working: nothing in them changes, only missing keys are appended, now with a comment.

Why: the explanation of a variable is written once (the schema) and shows up in the file, in the tooltip and in the generic page; the ranges are the loader's,
pinned by `crates/mc-server/tests/ext_schema.rs` (same key set and defaults as `EnchConfig`, every range accepted at its edges and refused one step outside,
the cross-field rules agree with `validate`). A schema key forgotten when the loader grows a key fails that test.

Alternatives: depend on `mc-core` / `mc-server` from the manager to reuse `EnchConfig` (rejected: pulls the whole game into a lightweight app); make the loader
read its ranges from the schema (rejected for now: touches the parser of a file other slices own; the pin test gives the same safety); a hand-made table in the
manager (rejected: the explanation would be written twice).

DMD plugs in: its file already has the format, so its page works today from the comments (kinds and ranges inferred; no Defaults button because a comment does
not state the default). To get Defaults, move DMD's `KEYS` table into `mc-settings::ext_dmd` (the rows have section, default and comment already; the kind and
range need adding) and give `ext_files::SPECS` a `schema`.

Evidence: `mc-settings` ext tests (editor, generic reader, checks); `server-manager` `ext_pages::tests` (every enchanting key has a control and a tooltip, load-edit-save-load
keeps comments and values and changes only the edited lines, out-of-range and cross-field values are flagged and block Save, Defaults, search, a DMD-style
file and an arbitrary commented file get pages, plain files and `server.properties` do not); `mc-server` `ext_schema` tests.
