## D-pending: SET-6 - the Server Manager's extension rows come from the `mc-settings` registry

What: `props.rs` keeps only the vanilla 1.6.4 keys in `KEYS` (the eight extension rows are gone from it). `extension_rows()` builds the
extension keys from the registry's server rows, in registry order: every `Side::Dedicated` row and the server key of every
`Side::Integrated` row, minus the vanilla keys (`view-distance`, which the integrated server's view distance maps to, stays in `KEYS`).
Each row carries the registry's label (shown bold, the key in grey beside it) and hint (the one-line help, the Properties tab's tooltip).
The kind comes from the control (Toggle -> Bool, Slider -> Int(min, max)); the default is the registry's, in the file's words
(`on` / `off` -> `true` / `false`, as `default_value(false, true)`). `find()` looks in `KEYS` then in the rows and returns an owned
`KeyDef` (`KeyDef` is `Copy` now). `mc-settings` moves from dev-dependencies to dependencies of `server-manager` (no dependencies of
its own, so no new weight). `ui_props::extensions_tab` iterates the rows; the Properties tab lists the rows as its second group.
The client's `share_skin` row gets a comment pointing at the server's `share-skins` row (the server's permission).

Why: the eight rows and their defaults were typed twice (the manager's table and the registry) and only a test kept them equal.
One table now; a new server key is one registry row. The Extensions tab shows the game's labels (Simulation, Announce Achievements,
Enchanting Rework, ...), so a player who knows the game's Gameplay page finds the same words.

Alternatives: keep the table and generate the registry (rejected: the registry is the one place a setting is added, and it carries the
labels and hints the game shows); make the extension rows `const` by a build step (rejected: 8 entries, a `Vec` per frame costs nothing).

No behaviour change: the same `server.properties` keys, the same defaults (asserted: `announce-achievements` false, `share-skins` true,
`simulation-distance` 7, ...), the same value checks (ranges from the sliders: 1..15, 0..80, 0..15). Old files keep working: nothing
is renamed, unknown keys are kept as before. The row order changes to the registry's (the Gameplay rows first), and the help text is the
registry's one-sentence hint instead of the longer text the table had.

Evidence: `props::tests::the_extension_rows_are_the_registrys_server_rows` (8 rows; key, label, hint and default equal the registry's
server rows; every registry server key is a row or a vanilla key; the defaults the server has always had), `the_key_table_and_the_extension_rows_have_no_duplicates`,
the existing props round-trip tests (unchanged). `remote.py test --vm aws -p server-manager -p mc-settings`: 42 passed, 0 failed.
