# World Studio / content packs: crash and corruption audit (2026-11-11, read-only, origin/main df9e93ada)

Scope: worldgen config + pack read, content packs (entities, loot, structures, atmosphere), pack sync, world store/versions, Studio
undo/save, Studio Vulkan preview. No cargo run: the findings come from reading the code. Ranked by severity x likelihood.

## Findings

1. **Loot fan-out has no budget and no cycle check: the server hangs or runs out of memory** (high confidence)
   - Code: `crates/mc-content/src/loot.rs:41-47` allows 32 pools x 1000 rolls; nested `Table` entries recurse up to `MAX_DEPTH = 8`
     (`crates/mc-core/src/loot.rs:309`, `:535-541`, roll loop `:488`). Only *missing* references are checked (`mc-core/src/loot.rs:90`), not cycles.
   - Scenario: a table whose pool (rolls 1000) points at itself, or a chain of 8 tables, gives 1000^8 picks. Without nesting, 32 x 1000 picks
     x `set_count` 640 with `drop_singly` gives ~20M items from one mob.
   - Effect: a chest of a custom structure is filled during population (`structure/custom.rs:418-422` -> `world/loot_sites.rs:93-96`, which
     collects into an unbounded Vec). The server hangs inside chunk generation and does so again on every restart. A mob drop floods the world with items.
   - Fix: reject cycles when the packs are read (DFS over `LootTable::references`, `mc-content/src/loot.rs:732`, across the world's tables). Add a
     per-roll budget in `Engine` (emitted stacks / picks, e.g. 4096; a chest can only hold 27).
2. **Structure `foundation_block` 160..=169 panics the server** (high confidence)
   - Code: `crates/mc-content/src/structures.rs:252` accepts 1..=173. `World::set_block_with_metadata` asserts PLACEABLE
     (`crates/mc-core/src/world.rs:2425-2429`), which has no 160-169. The foundation is placed at `structure/custom.rs:380-389` during population.
   - Effect: a panic in population, which comes back on every start (spawn area / that chunk).
   - Fix: validate with `mc_worldgen_config::is_generatable_block` (`validate.rs:60`). Also refuse ids that make no sense as a foundation
     (block entities, two-block blocks, 36 piston extension).
3. **A missing stamp silently changes terrain; the stamp library is process-global** (high on the code, medium on how likely it is)
   - Code: `ScatterSet::new` drops entries whose sha is not in the library (`crates/mc-worldgen-config/src/stamps.rs:694-702`). `load_dir` skips bad
     files without a word (`stamps.rs:377-390`). `WorldGenStore::open` never checks that the stamps its versions name are there (`store.rs:189-193`).
   - Scenario: `worldgen/stamps/<sha>.stamp` is deleted, damaged, or not copied with the world. New chunks then come out without the sculpted
     features, so seams appear, and the hash check passes (the config names only the sha).
   - Second scenario: the library is per process and fed by every pack read (`mc-content/src/pack.rs:651-654`, including client-downloaded and
     browsed packs). An integrated server can therefore generate differently from a dedicated server for the same world.
   - Fix: at `WorldGenSetup::open`, check `stamps::referenced` of the active and blend versions against the world folder. Refuse or log loudly, and
     log once in `ScatterSet::new` when an entry is dropped. Prefer a per-world stamp set over the global map.
4. **One failed version write can later make the world refuse to open** (medium; needs a crash or a full disk)
   - Code: `store.rs:299-306` writes the version with `create_new` + `write_all` (no tmp + rename). `open` lists every well-named file without
     checking it (`store.rs:173-178`). `add_version` finds an existing version by its name's hash (`store.rs:292-293`), so a re-publish of the
     same config returns the damaged number, `publish` activates it, and the next open fails at `store.rs:193`. That makes
     `host.rs:447` (`WorldGenSetup::open(&dir)?`) refuse the world.
   - Fix: write a tmp file and rename it (`write_atomic` exists). On a hash match, check that `load_version` succeeds before reusing the number.
5. **A tighter validator in a newer build bricks existing worlds** (medium)
   - Code: stored versions are loaded with `WorldgenConfig::load_with`, which re-runs range validation (`document.rs:149-156`, `store.rs:258`).
     The active version is checked on every open (`store.rs:193`).
   - Effect: any new or narrowed `validate.rs` limit can turn a stored version invalid. Then the server or SP world refuses to open, and
     `ConfigLoader` (`store.rs:477-481`) silently turns blending off for old versions.
   - Fix: stored versions are trusted. Load them with parse + migrate + hash check, and report validation issues as warnings.
     `deny_unknown_fields` has the same risk whenever a key is removed.
6. **Studio "Apply pack to world" writes before checking that the world is in use** (high on the order, medium on the effect)
   - Code: `world-studio/src/content_ui.rs:361` calls `add_pack` (copies the pack, writes `lock.json`, with no in-use check in
     `mc-content/src/world.rs:325`). Only after that does `apply_config` check `world_in_use` (`mc-core/src/worldgen_upgrade.rs:384`).
     Remove / Move / Toggle (`main.rs:758-769`) never check.
   - Effect: with the world open in a game or server, the pack lands half-applied. The running server later saves its stale lock over it
     (`world.rs:192-198`), and the pack's worldgen auto-applies at the next start (`host.rs:200-213`).
   - Fix: call `world_in_use` first in `apply_pack_to_world` and in every Studio content action on a world folder.
7. **The preview height differs from the world's** (medium)
   - Code: `gen3d.rs:694-696` and `:869-871` take the preview top from the config's `terrain.max_height` (clamped 256..512). The real generator caps
     it at the world's bounds (`mc-core/src/overworld.rs:311-317`, set from `bounds.txt` at `host.rs:457-462`).
   - Effect: a config or pack with max_height 512 on a world with vanilla bounds shows peaks above 256 in the preview that the world cuts off.
     `validate::Context` has no bounds either (`validate.rs:24-27`), so nothing warns.
   - Fix: put the opened world's `WorldBounds` into `Request` and `Context`, and warn when max_height is above the world's top.
8. **Low-severity findings**
   - Custom structures: `clear_above` stops at y 255 (`structure/custom.rs:373`), so it is wrong in tall worlds.
   - `Biome::custom_shaped` leaks one Biome per distinct definition into a linearly scanned Vec (`mc-core/src/biome.rs:110-132`). Every
     Studio slider value and every changed `MCRS|Biomes` defs message (`client/src/net_client/mod.rs:967`) adds one, and the Vec grows for the
     whole session.
   - The live connect replaces the document without the unsaved-changes prompt (`world-studio/src/main.rs:593-595`), so edits made while
     connecting are lost.
   - A 0-byte offer item never completes a client sync (`mc-content/src/wire.rs:369-374`, the server skips empty items at `:262`). Only a
     malicious server can send one.

## Checked, no finding
- Pack zip limits and inflate caps: `mc-worldgen-config/src/pack.rs:298-366`, `mc-content/src/pack.rs:569-630`.
- Graph cycle and size checks: `graph.rs:611-634`, `:694-792`.
- NaN and range checks across `validate.rs`.
- Content validation: entities (`entities.rs:363-375`), atmosphere (`atmos/def.rs`), texture sides (`pack.rs:809`).
- Biome ids: the unknown-id fallback (`biome.rs:63`, `biome_source.rs:76`), the remap by name on import (`pack.rs:553-602`), and the content
  ids, which are keyed by string on the client (`content_entities.rs:49-69`).
- Admin socket: 127.0.0.1 only, with a token.
- Undo/redo and atomic save of the config: `world-studio/src/model.rs:192-285`.
- GPU preview: RAII buffers, retired descriptor sets, `Scene::drop` waits for the device (`render-vk/src/studio/scene.rs:726-733`), and an
  ALL_COMMANDS barrier before the arena uploads (`host.rs:243`).
- Client seed-generated LOD: `mc_lod::Source::Seed` exists (`mc-lod/src/section.rs:12`) but there is no generator path yet, so there is nothing to audit.
