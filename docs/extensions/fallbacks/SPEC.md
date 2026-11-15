# FALLBACKS: every new block, item and entity has a vanilla stand-in (rollback safety)

User request 2026-11-13: "a fallback for every new block or mob addition, so if we need to roll back a world or client it doesn't cause
immediate crashes; every new block should have a fallback texture and model, same with entities, handed to unsupported clients."
Status: F1-F6 done and integrated with batch 4b + zstd (2026-11-13; this batch ships at COMPAT 33, `FLOOR_LEVEL` stays 32 = the level F1 landed at; the first build of this batch is the floor). F1 table + guard, F2 simulation tolerance, F3 network substitution, F4 client unknown visuals, F5 world file, F6 the
rollback test (`mc-server/tests/rollback_unknown_ids.rs`). **Rollback floor = the first build that contains F1-F6** (`fallback::FLOOR_LEVEL` 32): rolling
a world back to that build or any later one is safe; rolling back to an earlier build is not (it panics on new ids and drops new items). Mark that build
"rollback floor" in `docs/BUILDS.md` when it is built. User-facing note: `docs/extensions/fallbacks/USER-NOTE.md`.

## 1. Survey: what is not vanilla today

| Kind | Ids / names | Where | How it reaches clients today |
|---|---|---|---|
| Blocks (backports) | 200 stonecutter, 201 stained glass, 202 stained pane, 203 observer, 204 wither rose, 205 inverted detector | `mc-backports/src/ids.rs:15-20`, props `mc-core/src/bp_ext/blocks.rs:144` | raw ids to every client (no gate); `MCRS\|Ext` flag bits are server -> client only (`ext_net.rs:13`) |
| Blocks (VOX) | 206-212, 214, 215, 217, 218 (213 lectern dropped, 216 bell no block) | `ids.rs:25-42`, `bp_ext/vox_blocks.rs:115` | raw, no gate |
| Blocks (Custom Art) | 232 easel, 233 disc lathe | `custom_art/mod.rs:31-34` | raw, no gate |
| Block (Sonar, batch 3b) | 240 | branch a41f6b808 `mc-core/src/sonar.rs:28` | **substituted** (note block 25) for clients without `MCRS\|Sonar`, only while `sonar` is on (`mc-server/src/sonar_sub.rs`, at `Net::send_encoded`) |
| Items | block items = block ids; 2400 custom painting, 2401 blank disc, 2402 custom disc; 2300-2399 reserved (unused) | `custom_art/mod.rs:36-40` | raw |
| Sub-ids of vanilla items | 19:1 wet sponge, 99/100:14-15 mushroom cap/stem | `ids.rs:54-59` | raw (vanilla meta values: harmless) |
| Enchantments | 61 luck of the sea, 62 lure, 8 illumination | `ids.rs:45`, `illum.rs:16` | raw in item tags |
| Block entities | barrel = `Chest`, lathe = `RecordPlayer`, `Sonar` (3b) | `vox_blocks.rs:98` | packet 132 only for vanilla kinds |
| Entities | Custom Painting (a `Painting` + `CustomArt` compound), VOX villager `Vox` compound | `entity.rs:1210`, `world/vox/nbt.rs` | painting spawn on `MCRS\|Art` (gated, `chan_gate.rs`); villager = vanilla villager (profession int stays 0..4) |
| Windows / packets / stats | windows 12 stonecutter, 13 easel, 14 lathe; packets 240-243 (proto2, negotiated); `MCRS\|*` channels (gated); stats `0x0B00_0000+` | `ids.rs:48-50`, `mc-net/src/proto2.rs` | windows sent raw; packets/channels negotiated |

No new entity kind exists yet (`Entity`, `MobKind`, `HangingKind` are vanilla + CustomPainting). The first one (VOX or later) needs this spec.

## 2. Survey: what happens TODAY when a build meets an id it does not know

| Case | Today | Verdict |
|---|---|---|
| Server: unknown block id in a chunk | stored raw, saved back; but 61 `block::by_id(id).expect("registered")` sites panic on touch: collision `world/entities.rs:2341`, liquids `world/liquid.rs:241`, explosions `world/explosion.rs:291`, AI `world/ai.rs:619`, `block_logic.rs:38` | **crash** |
| Client: unknown block id in chunk data | mesher skips it (`block_renderer.rs:1875`: invisible), then `game/remote.rs:305/1046` (collision), `particles/rain.rs:52`, `weather.rs:82` panic (confirmed by the 3b review: 0.7.10 panics on a Sonar) | **crash** |
| Known block entity on an unknown block (barrel 207 holds a `Chest`) | `chunk.rs:562` `add_block_entity` stores it only if the block has a BE: silently dropped, gone on save | **data loss** (barrel contents) |
| Unknown block-entity id | `chunk.rs:1395` `KeptBlockEntity`, written back `chunk.rs:1100` | ok (inert) |
| Unknown entity id | `world/band_load.rs:666` `foreign_entities`, written back `world/storage.rs:846` | ok (inert, invisible) |
| Unknown item id in chests, player/ender inventories | `chunk.rs:1625` `read_item_stack` returns None: slot emptied | **data loss** |
| Item entity / item frame with an unknown item | `entity_nbt.rs:992` item entity `removed` | **data loss** |
| Unknown item stack in a live inventory (net or kept) | `inventory.rs:109`, `menu.rs:318` `item::by_id(..).expect` on merge/click | **crash** |
| Villager `Vox` compound with a newer `V` or unknown profession | `world/vox/nbt.rs:174/179`: seen as new, record rewritten on save | **data loss** (VOX state) |
| Unknown mob type in AddMob (24) | `net_client/entities.rs:919` returns false | ok (invisible) |
| Unknown window type (100) | `game/remote.rs:2292` ignored | ok |
| Unknown enchantment id | tooltip skips it (`item_render.rs:527`), tag kept | ok |
| Unknown packet id from a newer server | 1.6.4 frames have no length: stream desyncs | disconnect (rule: new packets only after negotiation; already followed) |
| `backports.json` stamp of a newer format | refused (`stamp.rs:78`), ignored by `host.rs:406` | ok |
| A vanilla or pre-VOX client on our server | gets raw 200-233 ids: same panics as the client row | **crash** |

## 3. Contract (one shared table, `mc-core/src/fallback.rs`)

```rust
pub enum Meta { Zero, Keep, Map(fn(i32) -> i32) }
pub struct BlockFallback { pub id: i32, pub key: &'static str, pub since: u32, pub to: i32, pub meta: Meta }
pub struct ItemFallback  { pub id: i32, pub key: &'static str, pub since: u32, pub to: i32, pub damage: Meta, pub keep_tag: bool } // to = -1: not sent
pub enum EntityFallback  { Vanilla, As { kind: &'static str, mob_type: i32 }, Marker }  // Marker = not sent to that client
pub enum BeFallback      { Vanilla, Keep, Drop }                                       // packet 132 of a Drop kind is not sent
pub static BLOCKS: &[BlockFallback]; pub static ITEMS: &[ItemFallback]; pub static WINDOWS: &[(u8, u32)];
pub fn entity_fallback(e: &Entity) -> EntityFallback;    // exhaustive match over Entity/MobKind/HangingKind, no `_` arm
pub fn be_fallback(be: &BlockEntity) -> BeFallback;      // exhaustive match, no `_` arm
pub static UNKNOWN_BLOCK: BlockProps;                    // the generic placeholder (below)
pub fn set_world_rows(rows: Vec<BlockFallback>);         // F5: stand-ins declared by the world file for ids this build lacks
pub fn client_level(...) -> u32; pub const LEGACY_LEVEL: u32 = 30; pub const VANILLA_LEVEL: u32 = 0;
```

- `since` is the `mc_update::COMPAT` that introduced the id (every id that exists now: 30; Sonar 240: 31). A client below `since` gets `to`.
- **Stand-ins (the user may change any row):** 200 -> 98 stone bricks; 201 -> 20 glass (meta 0); 202 -> 102 glass pane; 203 -> 23 dispenser (meta & 7);
  204 -> 38 rose; 205 -> 151 daylight sensor (meta kept); 206 -> 118 cauldron; 207 -> 54 chest (meta 0/1 -> 2, else kept; same `Chest` BE);
  208 -> 118 cauldron; 209 -> 5 planks; 210/211/212/215 -> 58 crafting table; 214 -> 145 anvil (0); 217 -> 85 fence; 218 -> 47 bookshelf;
  232 -> 58; 233 -> 84 jukebox; 240 -> 25 note block. Items: block items as their block (damage 0); 2400 -> 321 painting; 2401/2402 -> 2256 record 13.
  Windows 12/13/14: not opened for a client below `since` (the use does nothing for it). Custom Painting: `Marker` (as today).
- **The generic unknown** (`UNKNOWN_BLOCK`, for an id this build has no row for and the world file does not declare): solid full cube, stone material,
  opaque, hardness -1 (survival-unbreakable), resistance 6 000 000, piston behaviour 2 (immovable), no drops, no ticks, no use, no BE. It cannot be
  destroyed by play, so the raw id survives until the newer build returns. Sent as 7 bedrock to clients below the floor, drawn by floor+ clients as
  a full cube with the `mcrs_unknown` sprite (code-drawn 16x16, dark grey with a magenta "?"; no asset file). Unknown items: placeholder
  `ItemProps { max_stack 64, has_custom_data: true }`, the `mcrs_unknown` icon, the name "Unknown item <id>".
- **Placeholder scope (parity):** blocks 174..=4095 that `block::by_id` lacks; items 174..=255 and >= 2300 that `item::by_id` lacks. Vanilla gaps
  (422..2255, 2268..2299) keep vanilla behaviour (dropped). Vanilla worlds and the oracle never hold those ids, so no golden changes. `/give` and other
  commands refuse placeholder ids (`fallback::is_placeholder_item`).
- **Completeness test (the guard against skipping):** `fallback/tests.rs`: for every id 174..=4095 with `block::by_id(id)` not the placeholder there is
  a `BLOCKS` row; the same for every item id 0..=32000 outside the vanilla item table; each `to` is a vanilla id (`<= 173` / vanilla item table);
  `since <= COMPAT` (test in `mc-net`, which sees `mc-update`); `entity_fallback`/`be_fallback` are exhaustive matches (a new variant does not
  compile); every save id `save_id` can emit outside the vanilla list has an `As` or `Marker` row; client side, every row's `id` has a render row or
  falls back to `mcrs_unknown` (`client` test). A new id without a row fails CI.

## 4. Network (server substitutes per client)

- **Announce:** a new client -> server channel `MCRS|Ids`, body `[1 u8][level u32 = COMPAT]`, sent right after `REGISTER`. Level inference when absent:
  `MCRS|Ext` and `MCRS|Vox` registered -> `LEGACY_LEVEL` 30 (today's Rust clients know 200-233; `MCRS|Ext` alone is a client from before the VOX blocks 206-218: level 0); nothing -> `VANILLA_LEVEL` 0 (every non-vanilla id substituted).
  `MCRS|Sonar` registered without `MCRS|Ids` -> 31. Never a kick (user 2026-11-11).
- **Rewrite:** generalise `sonar_sub.rs` into `fallback_sub.rs`, table-driven: the same packets (5, 20, 40, 51, 52, 53, 56, 61, 103, 104, 240, 242, 243)
  map every block/item whose row `since > level`; plus 23/24 entity spawn types (`EntityFallback::As` -> its vanilla type and only the synced entries
  that type has; `Marker` -> spawn and its later packets not sent), 132 (`BeFallback::Drop` not sent), 100 (window refused). Only players with
  `level < max(since)` pay anything; the late-REGISTER resend and the inline chunk compression of the sonar code are kept. The Sonar becomes a row.
  Chunk rewrite: inflate, scan the id bytes (and `Add` nibbles), deflate; skip packets whose `may_carry` is false.
- Not substituted: tags inside items (unknown enchantments are skipped by every client), LOD messages (the LOD store sends voxel states, not classes: a client below a row's `since` draws a hole for such a block in the distant terrain, never a crash; audit 1115 #10, accepted).

## 5. Rollback-safe storage (an older build with this code)

- Block ids: kept raw (already). Simulated as the world file's declared stand-in's props with the `UNKNOWN_BLOCK` overrides (hardness -1, immovable,
  no drops/ticks/use/BE), or as `UNKNOWN_BLOCK` itself. Pending ticks of a placeholder block: kept verbatim, never fired, written back.
- A known block entity on a placeholder block (the barrel's `Chest`): kept verbatim in `kept_block_entities` (not dropped). Unknown BE / entity
  ids: kept as now. Unknown items: kept with their raw id, count, damage and tag (placeholder props), written back unchanged.
- VOX: a `Vox` compound with a newer `V` or an unknown profession is kept verbatim on the villager and written back as it was (VOX acts as off
  for that villager); same rule for every future versioned sub-record ("unknown newer = keep raw, never rewrite").
- **World file `<world>/mcrs/fallbacks.json`** (`{"format":1,"blocks":[{"id":240,"key":"sonar","since":31,"to":25,"meta":"zero"}],"items":[...],
  "entities":{"<SaveId>":"Chicken"|"marker"}}`): every build with this code writes all its rows on world open (cheap, atomic write) and reads it
  on load; rows for ids it lacks feed `set_world_rows`, so a rolled-back server shows the declared stand-in (not bedrock) and still sends the raw id
  to clients whose level >= `since`. Separate from `backports.json` (whose format bump older builds refuse).
- Known limit: a rolled-back server simulates a stand-in, not the real block (a pane drawn by a new client collides as a full cube; breaking is
  refused). Foreign entities stay invisible on a rolled-back server (kept, not ticked).

**The floor.** Builds before this code panic on new ids and drop items: they are NOT safe rollback targets. The first build with F1-F5 is the
rollback floor; `docs/BUILDS.md` marks it ("rollback floor") and the Server Manager's rollback list warns below it.

## 6. Settings

No registry row (recommended): this is a safety net, not a behaviour change. It is always on; with vanilla data (ids <= 173, vanilla items) nothing it
does is observable, and a vanilla client is helped, not changed. Rule 3 exception recorded here. No hint text.

## 7. Packages (disjoint files; sizes; tests)

| # | Package | Files (owner) | Size | Tests |
|---|---|---|---|---|
| F1 | Contract + table + guard | `mc-core/src/fallback.rs`, `mc-core/src/fallback/tests.rs`, `mc-core/src/lib.rs` (mod line), `mc-net/src/ids_channel.rs` (+ `lib.rs` mod line) | M | completeness (section 3), stand-ins vanilla, `since <= COMPAT`, `MCRS\|Ids` round trip |
| F2 | Simulation tolerance | `mc-core/src/block.rs` (`by_id` -> placeholder/world row), `item.rs`, `chunk.rs` (read_item_stack, add_block_entity keep, pending ticks), `entity_nbt.rs` (item entity), `world/vox/nbt.rs` + villager save, command `give` refusal | M-L | unknown block: walk into, flow water, explode, piston, path -> no panic; barrel `Chest` on 207-unknown survives save; item 2350 in chest/inventory/item entity round trips byte-equal; Vox V=99 round trips |
| F3 | Network substitution | `mc-server/src/fallback_sub.rs` (from `sonar_sub.rs`), `mc-server/src/ids_net.rs`, hooks in `mc-server/src/lib.rs`/`handler.rs`; client announce in `client/src/net_client/mod.rs` | M | per-packet rewrite (as sonar's tests) for levels 0/30/31; 23/24 type + metadata filter; Marker hides all packets; 132/100 refusal; no byte changes at level >= max |
| F4 | Client unknown visuals | `client/src/block_render_table.rs`, `block_renderer.rs` (unknown -> cube), `item_render.rs`, `atlas.rs` (`mcrs_unknown` sprite), item names | S-M | mesh of id 241 is a cube with the sprite; item 2350 icon/name; client collision/rain/weather with id 241 no panic |
| F5 | World fallback file | `mc-core/src/fallback/world_file.rs`, one call in `mc-server/src/host.rs` and the integrated start | S | write/read round trip; rows for unknown ids reach `set_world_rows`; newer format ignored |
| F6 | Rollback test | `mc-server/tests/rollback_unknown_ids.rs` | S-M | world with ids 241/2350, BE "Future", entity "FutureMob", Vox V=99, barrel on unknown 207: load, 400 ticks with a player and TNT and water, save, reload: those records byte-equal |

**Order:** B3B-LAND first (F3 builds on `sonar_sub.rs`). Then F1; then F2, F3, F4, F5 in parallel (disjoint files; F2 and F5 meet only at
`set_world_rows`, defined in F1); then F6. Then bump COMPAT, build, mark it the rollback floor in `docs/BUILDS.md`. From then on every new
block/item/entity/window adds its row in the same commit (the F1 test fails otherwise).

## Decisions (user 2026-11-13)

- Fallbacks are **always on**: no settings row (section 6 stands).
- The stand-ins are the closest vanilla block / item / entity for each new id (the rows of section 3, built as `mc-core/src/fallback.rs` `BLOCKS` / `ITEMS`);
  the user can change any row later.
- The first build that contains F1-F5 is the **rollback floor** (`fallback::FLOOR_LEVEL` = `mc_update::COMPAT` 32 when F1 landed).

## F1 as built (for F2-F5)

- `mc_core::fallback`: `BLOCKS` (20 rows), `ITEMS` (23 rows), `WINDOWS` (3), `entity_fallback` / `mob_fallback` / `be_fallback` (exhaustive), the helpers `block_for(id, meta,
  level)`, `item_for(id, damage, level) -> ItemFor`, `window_allowed`, `client_level(announced, ext, sonar)`, levels `VANILLA 0 / LEGACY 30 / SONAR 31 / FLOOR 32`.
- Placeholders: `UNKNOWN_BLOCK` (id -1) and `unknown_block_for(id)` (the same props with the real id, for `block::by_id`), `UNKNOWN_ITEM` / `unknown_item_for(id)`,
  `is_placeholder_block` / `is_placeholder_item` (pure predicates over today's `by_id`: F2 changes `by_id` to answer them), `unknown_sprite()` (16x16 RGBA drawn by code,
  sprite name `UNKNOWN_SPRITE` = `mcrs_unknown`: F4 registers it in the atlas), `unknown_item_name(id)`.
- A client below `FLOOR_LEVEL` gets a placeholder id as bedrock (`PLACEHOLDER_STAND_IN` 7); a world row (`set_world_rows`, F5) replaces that by the declared stand-in.
- `mc_net::ids_channel` (`MCRS|Ids`, `[1][level u32]`): `encode` / `decode` / `registers` / `level(register_data, announced)`. Nothing sends or reads it yet (F3).
- The Sonar and Custom Art strip routines already read the table (`stand_in_block` / `stand_in_item`); `sonar_sub.rs` still has its own packet walk (F3 replaces it with
  `block_for` / `item_for`).
- Not rows: the vanilla sub-ids (19:1, 99/100:14-15: harmless meta values), enchantments, statistics.

## F5 as built

- `mc-core/src/fallback/world_file.rs`: `<world>/mcrs/fallbacks.json`, format 1 (`format`, `compat`, `build`, `blocks`, `items`; `meta` / `damage` = `"zero"`, `"keep"` or 16 values). `install(dir)` on world open (feeds `set_world_rows` / `set_world_item_rows` with the rows of ids this build lacks; clears them for a world without a usable file), `write(dir, COMPAT, build)` on every save and at world creation (own table + kept foreign declarations, skipped when identical, atomic rename). Corrupt / newer-format file: own table only, a message on stderr.
- `Meta::Table` (16 values) carries a newer build's `Meta::Map`. Item rows too (`world_item_row`, used by `item_for`). The `entities` map of section 5 is not written: a rolled-back server never simulates foreign entities and `entity_fallback` is exhaustive over the kinds it knows.
- The simulation of a placeholder block stays `UNKNOWN_BLOCK` (the file's stand-in feeds the packets, F3, not the collision shape).

## F6 as built

- `mc-server/tests/rollback_unknown_ids.rs` (one test, zlib regions only): the new build saves a world holding all 20 block ids and 23 item ids of the table, the
  Sonar / barrel tile entities, chests, two player inventories and dropped items with new items (tagged), a Custom Painting, a villager's `Vox` record, an
  unknown entity (`FutureMob`) and tile entity (`FutureTile`), unknown block ids (3000, 255), pending ticks of new blocks. An OLDER build (hook
  `fallback::set_older_build`: `block::registered` / `item::registered` answer `None` for every id of the table, the Sonar tile entity and the Custom Painting
  are unknown kinds, VOX off) loads it, ticks 400 times with flowing water, two explosions and a walking villager beside the blocks, serves a vanilla client and a
  full client (the vanilla one meets only vanilla ids, no window 12-14, no Sonar tile; the full one gets the real ids), saves; the new build loads it again and
  every block, tile entity, pending tick, item, painting, Vox record, unknown entity, inventory and `fallbacks.json` is byte-equal to the first save.
- The mask lives in `mc-core` (`fallback::older_build`, `lacks_block`, `lacks_item`; consulted only for ids above vanilla). The client's mesh of a placeholder id is
  F4's own unit tests (`block_renderer::unknown_tests`): the client crate is a binary, so a process-wide mask would race its unit tests.
