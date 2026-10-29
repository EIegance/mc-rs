# Overnight report, 2026-10-29

**Build: `dist/mc164-rust-personal-v0.6.22-92b554e4.zip`** - full check passed (tests on Azure; one known timing flake, blend_quality, passes on retry; screenshots 414/414).

All compiling ran on the Azure VM; your PC only did the screenshot pass. Usage: the night window ended at 11 % (cap 12),
the 06:30-11:30 UTC window at 11-12 % (cap 15).

## Landed (main, pushed)

**World Studio / content**
- **Content-pack world gen on existing worlds (your bug):** an existing world with no `worldgen/` folder ignored a pack's
  world gen. Now, at the next start, the server makes a zip backup, switches custom world gen on at the world's own height
  (no deep/tall upgrade) and applies the pack, blended at the old border. Fixed for the dedicated server, singleplayer
  (Edit World > Content Packs) and the Studio's Apply. **What you do: stop and restart the server once.** Explored chunks
  keep their terrain; new chunks use the pack.
- **ST-4 structures:** `.schematic` import/export, rotation/mirror of block data, village custom houses (weight, max per
  village, replace a vanilla piece, door faces the road), standalone structures (rarity, biomes, y mode), Studio
  Structures page with a village/structure preview.
- **ST-5 entity variants:** a base mob + texture, scale 0.5-2, attributes, AI preset, daylight burning, drops, XP,
  sounds, spawn rules (biomes, light, y, group size, weight); `/summon pack:name`; removing the pack turns them back into
  the base mob. Studio Entities / Spawns / Textures pages (texture sheet, no 3D turntable yet).
- **Terrain up to y 320+:** the Studio tells you when the height limit is too low and raises it in one click (a peak of
  320 needs a limit of ~352; needs a tall world). Tests reach y 374.

**Gameplay / QoL**
- **Orbit camera update:** max zoom 24 (setting up to 32), starts straight back along your view (F5 direction).
- **announceSleep gamerule** (default on): "`<name>` is sleeping in a bed." + "`n/m` players are sleeping. To skip to
  dawn, all players need to sleep in beds at the same time." **The exact Legacy Console wording could not be confirmed
  online** (sources in `docs/decisions/pending/announce-sleep.md`) - tell me the real text if you remember it.
- **Ping number in the tab list** (HUD page), **enderman griefing switch** (`enderman-griefing` in server.properties),
  **snow golem damage** (`snow-golem-damage`, default 1; singleplayer support is done and lands next).

**Backports** (plan: `docs/extensions/backports/PLAN.md`, all switches in the launcher's Backports page, on by default)
- **Foundation:** block ids 200-205 registry, asset manifest (79 files), the asset tool fetched 1.12.2 / 1.13.2 / 1.21.7
  jars + bedrock-samples and copied out only the needed files (~264 KB, personal builds only).
- **Fixes slice:** ghast fireballs aim at your middle; silk touch gives proper mushroom blocks; modern ender chest and
  witch sounds; hoes mine leaves/hay/sponge fast, axes break ladders fast; named tamed wolves, cats and horses announce
  their death to the owner.

**Tooling:** remote job ids are unique (two jobs started in the same second overwrote each other); the timing-sensitive
tests no longer fail checks under load.

## Waiting to land (after the full check that is running)
- **Backports placement slice:** floor/ceiling buttons, buttons and levers on top of fences/walls/signs, pane/bar
  centre post, a second minecart on a rail, spawn egg on a spawner, re-dye wool by crafting.
- Snow golem damage in singleplayer; more stack headroom for the spawn-prep tests.

## Running
- **ST-6 loot tables** (modern style; vanilla tables must roll exactly like 1.6.4).
- **Backports slice 4:** creative Ctrl+pick keeps block data; the modern F3 screen.

## Decisions worth a look (docs/decisions/pending/)
- `content-existing-world.md`: only a pack WITH a world gen part triggers the takeover; the World Generation setting
  alone leaves an old world vanilla.
- `backports-bp2.md`: with the floor-button switch off, existing floor buttons follow the 1.6.4 rule (may pop off).
- `backports-bp1.md`: pet death messages come from the killing blow only (1.6.4 mobs have no combat tracker).
- `st-5.md`: Studio pages for entities use plain rows, not the ST-1 row widget.

## Not checked in game (please try)
Orbit camera update, floor buttons and pane posts (after the next build), structures in villages, entity variants,
the ghast aim, the tab ping number, the content-pack takeover on your server world.
