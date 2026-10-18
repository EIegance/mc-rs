# Writing mods for the 1.6.4 Rust remake (draft)

> **Status: planned API.** This guide is written from the design (`docs/decisions/pending/item3-mod-system.md`)
> before the code exists. Every item marked *(planned, Mn)* lands in that slice of the plan (design section 7); names
> may still change. Nothing here works today unless it is marked *(exists)*.

## 1. The idea in five lines
- The game's core is a bug-for-bug port of Minecraft 1.6.4. It is never changed to suit a mod; mods change it from the
  outside.
- A mod is a **Rust crate** plus a **`mod.toml`**. The launcher compiles your mod **into** the game, and the plain
  game binaries never contain it.
- Your mod does nothing until a **session** (a world, a join, a server start) activates it. Everything it adds lives
  in that session and disappears with it.
- Everything you own carries your **namespace** (`yourmod:thing`): ids, NBT keys, channels, files, assets. That is how
  the game detects conflicts, strips a world for vanilla, and removes your mod from a world.
- Whether players need your mod to join a server is worked out **from what you register**, not from what you declare.

## 2. A mod folder
```
mods/marble/
  mod.toml              the manifest (section 3)
  Cargo.toml            a normal library crate; depends on mc-modapi
  src/lib.rs            pub static MOD: ModDef = ...
  assets/marble/        textures/blocks/marble.png, lang/en_US.lang, sound/... (1.6 resource-domain layout)
  patches/              only for patch mods (section 8)
```

```rust
// src/lib.rs (planned, M2 for events and commands, M5 for blocks)
use mc_modapi::prelude::*;

pub static MOD: ModDef = ModDef { manifest: include_str!("../mod.toml"), init };

fn init(r: &mut Registrar) {
    let marble = r.blocks().add("marble", BlockDef::like(vanilla::block::STONE).hardness(1.5).fallback(vanilla::block::STONE));
    r.items().block_item(marble);
    r.commands().add("marble", 0, "/marble", |ctx, _args| ctx.reply("Marble is here."));
    r.events().player_join(|ctx, player| ctx.tell(player, "This server has marble."));
}
```

## 3. The manifest (`mod.toml`)
The full field list is in the design's section 2.1. The parts you always write:

| field | meaning |
|---|---|
| `id` | your namespace: `[a-z][a-z0-9_]{1,31}`; `minecraft`, `core`, `mcrs`, `client`, `server` and `launcher` are reserved |
| `version` | semver, the same as in `Cargo.toml` |
| `api` | the `mc-modapi` version you wrote against |
| `side` | `client`, `server` or `both`; the game checks it against your registrations |
| `[depends]`, `[optional]`, `[conflicts]`, `[order]` | other mods, semver requirements, load order hints |
| `[systems]` | the slots you **override** (exclusive) or **wrap** (stackable), the core **params** you set, your **patches** |
| `[[options]]` | settings the launcher draws for you (bool, int, choice, text); `sync = true` makes the server's value win |

If you register an override, a param or a patch that `[systems]` does not list, the session refuses to start and says
which entry is missing. The launcher checks conflicts from the manifests before it builds anything, so they have to be
complete.

## 4. What you can hook into

| kind | what | examples | side |
|---|---|---|---|
| **registries** | new content under your namespace; numeric ids are allocated per world, never chosen | blocks, items, entities, biomes, recipes, loot, commands, sub-channels, sounds, textures, renderers, screens, key bindings | content ids: both; renderers / screens: client; recipes / loot / commands: server |
| **events** | observe, add, or cancel at fixed points, in vanilla order | tick start / end, player join / leave, chat, command, block placed / broken, entity spawned / died, chunk generated / loaded / saved, frame, HUD | the side of the point |
| **overrides** | take over a whole system (one owner per slot) or wrap it (`next` calls the code below you) | `core:worldgen.overworld`, `core:mob_spawner`, `core:block.<id>.<method>`, `core:command.<name>`, `client:sky` | from the slot catalogue |
| **params** | core constants made runtime | `world_height` (256 in vanilla) | both |
| **patches** | a source diff against the base, when no seam exists | anything | build-scoped |

**Your block's behaviour starts as vanilla's `Block`.** Every method of `BlockBehavior` defaults to the 1.6.4 base
class: no tick, drops itself, `onUse` false, and so on. Override what you need. `BlockDef::like(id)` copies a vanilla
block's properties. Vanilla code that compares literal ids (a crop checks `== FARMLAND`) will not recognise your
"farmland-like" block. To change that, wrap the crop's slot.

### Client-predicted systems (these make a mod *both*)
1.6.4 clients predict their own movement, block breaking speed, placement, item use timing and inventory clicks. A
server-side change to any of them desyncs a vanilla client ("moved wrongly", ghost blocks). So those slots are marked
*both* in the catalogue, and a mod that overrides them is required on the client.

## 5. Rules that keep the base install clean
1. **No global state.** Keep everything in what the registrar gives you: world data, entity / chunk extensions, your own
   `ModRandom`. Never use a `static mut`, a lazy global or a thread-local of your own.
2. **Never draw from vanilla's Randoms** (`World.random`, an entity's `Random`, `Math.random()`) unless your feature is
   meant to behave like vanilla code that draws them. An observer that draws one changes every later vanilla result.
3. **Namespace everything.** NBT keys on vanilla entities or items are `yourmod:key`. Files go under
   `mcrs/data/yourmod.dat`. Options and stats go to their sidecars.
4. **Iteration order matters.** If your code feeds vanilla systems in an order taken from a `HashMap`, use the core's
   `JavaHashMap` (the 1.6.4 order) or a sorted container.
5. **Panics name you.** Every call into your mod is tagged, so a crash report says "in mod marble, hook ...". Don't
   catch panics to hide them.
6. **Render through `rd::`** (renderer seam, item 2), never `gl::`, or the Vulkan backend breaks.

## 6. Servers, clients and joining
- **Server-only** mods (worldgen with vanilla blocks, AI, loot, commands, chat): anyone can join, vanilla 1.6.4 clients
  included.
- **Client-only** mods (renderers, HUD, sounds, keys): work on any server, vanilla included.
- **Both** (new ids, new packets, height, client-predicted systems): joining needs the same mods. The server compares
  registry digests, not version strings. A vanilla client is turned away at the handshake with the list of mods it
  needs; a Rust client with different versions is told exactly what differs. *(planned, M4)*
- A Rust client with *both* mods that joins a vanilla server switches them off for that session by itself.

## 7. Worlds
- A world remembers the content mods it was played with (`<world>/mcrs/mods.json`). Opening it without one of them
  offers: enable the mod, or strip its content into a **copy** (with a report). *(planned, M5)*
- **Vanilla export** strips every mod namespace into a new folder and reports what was dropped: blocks become your
  `fallback` or air, your items, entities and NBT keys are removed, and sections above y 255 are cut.
- Behaviour-only mods (no ids, no data) never block opening a world.

## 8. Patch mods (last resort)
If no seam exists for what you need, ship `patches/*.diff` against the base commit you name in `mod.toml`. A patch mod
is **build-scoped**: enabling or disabling it rebuilds. Two patches with overlapping hunks are a conflict, and two in the
same function get a warning. Prefer a patch that only **adds a hook call**: the project moves hooks that two mods need
into the base, and your patch then goes away. *(planned, M11)*

## 9. Testing your mod against the original game
The core is verified against golden data from the original 1.6.4 jar (`oracle/`). With
`MC_ORACLE_MODS=yourmod` *(planned, M2 / M5)*, the oracle suites run with your mod active:
- the suites you declare as changed (`[test] changes = ["worldgen*"]`) are listed with their first difference;
- **every other suite must stay identical**. That is the proof that your "ores only" mod did not move a mob.

Also run `crates/mc-game/tests/inactive.rs`: your mod linked but not enabled must be byte-identical to no mod.

## 10. Where things are in the core
See `docs/modding/AGENTS.md` for the map of files, and the doc comments at each extension point (`//!` headers of
`mc-core/src/block.rs`, `item.rs`, `entity.rs`, `world/tick.rs`, `overworld.rs`, the `tick_block` dispatch in
`world/liquid.rs`, `mc-net/src/skin_channel.rs`, `mc-server/src/handler.rs` and `Server::tick` in `lib.rs`,
`client/src/block_renderer.rs`, `client/src/entity_render.rs`, `launcher/src/profiles.rs`).
