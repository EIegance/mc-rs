# Primer for AI agents writing mods (draft, planned API)

Read `docs/modding/README.md` first (10 minutes). This page is the short list of where things are and what not to do.
API names are from the design (`docs/decisions/pending/item3-mod-system.md`) and land slice by slice (M1-M14). Check
that a name exists (`grep -rn "fn <name>" crates/mc-modapi`) before you use it.

## Hard rules
1. **Never edit the core to make a mod work** (`crates/mc-core`, `mc-server`, `mc-net`, `client`, `render-gl`). The
   core is bug-for-bug 1.6.4, and any change to it has to pass the full oracle verify. If you need a seam, write it up for
   the coordinator: the file, the function, the vanilla point, and why an existing slot is not enough. As a last resort,
   write a patch mod (README section 8).
2. **Everything you own is namespaced** (`yourmod:...`): ids, NBT keys, channels, files, assets, options.
3. **No global mutable state, no vanilla Random draws** unless your feature is meant to imitate vanilla draws (README
   section 5).
4. **The manifest is complete.** Every override, param and patch you register is listed in `[systems]`; `side` covers
   what you register.
5. **Render through `rd::`**, never `gl::`.
6. Python is `python -I`. Heavy runs go to the GCP VM (`tools/scripts/remote.py ... --vm gcp`), not the user's PC.

## Where things are (base code)
| system | file(s) | the seam you use *(planned)* |
|---|---|---|
| block properties / ids | `crates/mc-core/src/block.rs` (`by_id`, the static table from `block_table.rs`) | `r.blocks()` |
| block behaviour dispatch | `crates/mc-core/src/world/random_ticks.rs` (`random_tick_block`), `block_logic.rs`, `world/mining.rs`, `world/block_use.rs` | `BlockBehavior` methods; `core:block.<id>.<method>` slots |
| items | `crates/mc-core/src/item.rs`, `item_table.rs`, `world/item_use.rs` | `r.items()` |
| entities | `crates/mc-core/src/entity.rs` (`enum Entity`, `PathMob` + `MobKind`), `entity_nbt.rs` (`read_entity`) | `r.entities()`, `Entity::Modded` (M7) |
| world tick | `crates/mc-core/src/world/tick.rs` (`tick_server`), `world/entities.rs` | events `tick_start` / `tick_end`, chunk events |
| world generation | `crates/mc-core/src/overworld.rs`, `nether.rs`, `end.rs`, `populate.rs`, `world.rs` (`ChunkSource`), `perf/terrain.rs` (`TerrainSource`) | `core:worldgen.<dim>`, `.populate` |
| server, login, chat, commands | `crates/mc-server/src/lib.rs` (`Server::tick`, `on_login`), `handler.rs`, `netio.rs`, `commands/mod.rs` | server events, `r.commands()` |
| packets, custom payloads | `crates/mc-net/src/packets.rs`, `registry.rs`, `skin_channel.rs` (the K1 pattern) | sub-channels on `MCRS|Mod` (M4) |
| client rendering | `crates/client/src/block_renderer.rs`, `entity_render.rs`, `item_render.rs`, `rd::` (item 2) | render types, renderers (M6 / M7) |
| launcher | `crates/launcher/src/profiles.rs`, `game.rs`, mods tab (M1) | `[[options]]` in `mod.toml` |

## How to test a mod
1. Unit tests in your crate (`cargo test -p yourmod` on the VM: `remote.py test --vm gcp -- --profile release -p yourmod`).
2. **Inactive = absent**: `crates/mc-game/tests/inactive.rs` with your mod linked must stay byte-identical (M2).
3. **Oracle suites with your mod active**: `MC_ORACLE_MODS=yourmod` (M2 / M5) and the suites from `docs/ref/ORACLE.md`.
   Only the suites in `[test] changes` may differ, and each difference must be one you intended. Debug from the first
   difference (tick, packet bytes, `estate` field), as porters do.
4. Joining: a Rust client with and without your mod against a server with it (M4 tests show the pattern), and a vanilla
   client from `vendor-private/1.6.4/` when your mod claims to be server-only.
5. Vanilla export of a world played with your mod: the original server must load it (`tools/scripts/check_world_export.py`
   pattern), and the report must list what your mod lost.

## Report shape (when a coordinator asked for the mod)
Branch and commit, what the mod registers (from the session report), the suites it changes and why, the test lines,
and the seams you wished existed.
