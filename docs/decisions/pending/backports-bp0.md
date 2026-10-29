# Backports BP-0 (foundation): choices made

Spec: `docs/extensions/backports/PLAN.md` (user answers binding). What BP-0 built: `crates/mc-backports`, `Shown::Launcher` + the Backports
pages, `assets.tsv` + `backport_assets.py`, packaging, `docs/extensions/backports/ASSETS.md`.

- **Page titles** "Backport Fixes", "Backport Building", "Backport Gameplay", "New Blocks" (the plan said Fixes / Building / Gameplay): Video >
  Fixes and the Gameplay hub page already use those names and `parse_page` / the launcher list match by title.
- **`needs` across pages**: a row may need a toggle on its own page or on a page above it (the master `backports` is on the Backports page, the
  rows on its sub-pages). The registry test was relaxed that far and no further.
- **`bp_modern_f3`** is a launcher-only row on Backport Gameplay for now. The plan wants it in game too (Quality of Life, Live); BP-3 flips it
  to `Shown::Everywhere` on QualityOfLife with the feature, so the game shows no button that does nothing.
- **Server keys**: 28 rows are `.integrated("bp-<name>")` (the dedicated server's `server.properties`; the Server Manager lists them, its row
  count test is 50 now) and the master `backports` is `bp-master` there (a server key must differ from every client key); only `bp_witch_sounds` and `bp_modern_f3` are client-only. All default on; nothing reads
  them yet (BP-1 onwards), so the game is vanilla until a slice wires a feature.
- **Client keys**: launcher-only rows have no typed view in the client (like the orbit camera keys); they stay in `rust-extensions.txt` as
  registry keys and the features read them through the store.
- **`mc_backports::Backports::default()` is all off**, `from_settings` reads the keys with a missing key = on; `MCRS|Ext` v2 (`[2][u32]`) bits
  are fixed in the crate, the wire change itself comes with the first feature that needs a client flag.
- **fishing enchants** got a switch of its own (`bp_fishing_enchants`, user answer 5) beside `bp_fishing`.
- **Lead knot** is not in the manifest (user answer 10); lead sounds are 1.21.7's `leashknot/{break,leash1-3,unleash1-3}`.
- **Observer** textures come from 1.13.2 (user 2026-10-29; files `block/observer_{front,back,back_on,side,top}.png`); wet sponge and the inverted detector top stay 1.12.2.
- **Bedrock files** are fetched one by one from the pinned tag `v1.26.60.5` (the whole zip is hundreds of MB), sha1 pinned in the manifest.
- Not done in BP-0: the client resource root and sound fallback, `MCRS|Ext` v2 on the wire, the world stamp hook (the file API exists and is
  tested; nothing stores a backport id yet), `modern_ref.py`.
