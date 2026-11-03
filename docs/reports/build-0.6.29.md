# v0.6.29

**Files in `dist/`:** `suite-0.6.29-52672243\` (publish this), `Minecraft-1.6.4-RS-Setup-0.6.29.exe`,
`Minecraft-1.6.4-RS-WebSetup-0.6.29.exe`, `mc164-rust-personal-v0.6.29-52672243.zip`, `update-0.6.29-52672243.mcu`.
**Checks:** full gate green on this commit - 17,088/17,088 tests on Azure, screenshots 414/414 on your PC.
**Update compat 9:** every older client is offered this build.

## Install it
- **Through the Updates tab:** Server Manager > **Builds...** > **Publish** > choose `dist\suite-0.6.29-52672243` (host on
  port 25580 running). Both launchers show 0.6.29 on the **Updates** tab -> **Update** (only changed files download; close
  the game / Server Manager / Studio first). Your game server: run it from the updated install, or **Add client update...**
  with the `.mcu`.

## New
- **World presets** (Create World list and server `worldgen-preset`): `chalk-coasts` (white chalk cliffs on temperate
  coasts with flint bands and sea stacks), `grand-range` (a long snowy ridge with a gradual rise, ice on the tallest
  summits, a tree line, a calm valley; rivers avoid the peaks), `volcanoes` (stone cone over lush fertile land, hollow open at
  the crater with ledges of life, lava deep down), `frontier` (clay mesas with banded walls, buttes, hoodoos, dry valleys,
  canyon rivers), `beta-lands` (rare Beta 1.7.3 regions), `wonders` (all of them), plus `grand-range-tall`,
  `volcanoes-tall`, `wonders-tall` for tall worlds. Rates: about 1 region per 100 km^2 each (Frontier ~2.4).
- **`beta-1.7.3` preset:** the whole world made by an exact port of Beta 1.7.3's generator (matches the original bit for bit).
- **World Studio rework:** Vulkan-only viewport (GPU culling, far field ~1 km on by default, cave x-ray), a production-app
  layout (dark docked panels, menus, inspector, start screen, workspaces, shortcuts), a **Layers** panel replacing the node
  graph (old graph files convert or stay as a legacy layer), rare multi-biome **regions** with per-biome / per-region
  **rivers** (normal / avoid / valley / canyon), **rock formations** (sea stacks, spires, arches, buttes, hoodoos, boulders),
  the **volcano** cone + hollow, **custom trees** based on vanilla (with Y limits / tree lines), surface rules by height /
  slope / ocean distance with Y blending, strata, per-biome size, faster previews (an edit only regenerates its area; View >
  Preview detail skips passes), per-carver rarity in the deep.
- **Observers:** dust connects only to the back; arrow points to the output side and turns for vertical placement; chains
  into a sticky piston give a 1-tick pulse; an observer fires when it lands after any piston push.
- **Enchanting rework:** `table.unbreaking-any` (Server Manager enchanting page / the rework config) lets Unbreaking roll at
  the table on swords, armour, bows, tools and rods. Off by default - tick it to turn it on.
- **Far ring:** set `max-lod-render-distance` in server.properties to see past the server's view distance from saved
  chunks (near-zero server cost); client "Far Chunks" is on by default.
- **Fixes:** players changing dimension are shown in the right place right away ("Fix Traveller Position", World Rules, on);
  new overworld portals now face and sit as in vanilla (the other portal oddities you saw are vanilla 1.6.4).
- **Performance:** GPU occlusion culling on by default (about half the terrain GPU work in hilly areas); a "Chunk Self-Check"
  setting (Performance > Renderer: Off / Light / Full).

## Worth knowing
- Lone redstone dust in old worlds: with "Dust Dots" on (default), a lone dust powers only downward until you right-click it
  into a cross.
- Nothing in the new Studio has been tested by you yet - tell me what feels off.
