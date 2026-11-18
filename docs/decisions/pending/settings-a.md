# settings-a (package A of the settings audit)

- `Setting.view: View {Gfx, Ext, Store, Server, None}` says which part of the client holds a row. Default is Gfx (a new client row in no other list fails
  `every_key_of_the_code_is_in_the_registry_once`); `.ext()`, `.store()`, `.dedicated()` (-> Server); editor rows are None; `bp()` is Store.
- "Dry Nether and End" is now `.ext()` (it is in `ext_options::KEYS`), so the in-game edit reaches `ext_options` and the next world reads it.
- "Applies to the next world / after a restart" lines now also cover Store rows (Backports switches, update switches ...): `Store` keeps the map it
  was made with (`start_map`) and `pending()` compares resolved words (file word or registry default) against it. A launcher edit of the file
  therefore also shows as pending, which is correct.
- Store rows absent from the file show the registry default (no hard-coded ON); `backport::modern_f3` too.
- `backport::KEYS` removed (routing is by view). Other `KEYS` lists are slices; `DETAIL_BOOL_KEYS`/`BOOL_KEYS` stay arrays (they size statics).
- `ext_options` state is thread-local in test builds (like the settings store), so a test that edits an option cannot disturb another.
- Count asserts of schema files (ench 113, vox 379, SM ext_pages 113) are package B's files, left alone.
