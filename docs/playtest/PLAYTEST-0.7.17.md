# Playtest 0.7.17

New since 0.7.16. None of it has been played yet. Everything older is still covered by `PLAYTEST-0.7.16.md`.

## Villagers: your 0.7.16 playtest notes
- [ ] **One switch:** Gameplay > Villagers shows only "Villager Overhaul". The 9 parts are under "Customize Villagers..." and grey out when it's off. The launcher and Server Manager show one checkbox with a Customize fold-out.
- [ ] **Trade screen:**
  - 1.14 layout: the trade list (a red X when a trade is used up), "Farmer - Apprentice" over the XP bar, the cost slots and the result slot, an "Inventory" label.
  - The Needs and Village tabs fit; nothing overlaps at GUI scale 2 and 3.
- [ ] **Tooltips** draw above the item icons.
- [ ] **Workstation screen:** right-click a villager workstation. It shows the storage (read-only) and each level's requirements. A reached level has a green tick.
- [ ] **Guards:**
  - At night a patrol gears up at its one shared post, then patrols. They don't stand at the post all night.
  - They fight back at their workstation and when woken by a mob. An attack or siege wakes them; a monster that is just nearby doesn't.
  - Detection range is a bit larger (20/10).
  - They charge at about 5 blocks/s, no longer sprinting into hits.
  - Their arms open when they fight.
- [ ] **Doors** opened by villagers play at half volume.
- [ ] **Looks:**
  - Guards have player-length arms.
  - No arms go into the head in any animation, including babies' music.
  - Tools are held smaller, with the handle in the hands.
- [ ] **Bells:**
  - The wall-beam bell form is gone; old wall bells convert to the hanging or floor form.
  - The hanging bell's selection box sits on the model.
- [ ] **Gathering:** villagers stand in small groups across the meeting area. They no longer walk to the bell and stare at it.
- [ ] **Farmers:** they work a field row by row (nearest crop next), with no trampling and no back-and-forth.
- [ ] **Sleeping:** villagers lie on the mattress, head on the pillow, and can't be pushed by mobs or water.
- [ ] **Masons:**
  - For a hole high in a wall, the mason pillars up with dirt, repairs it, and takes the pillar down.
  - A mason stuck in a pit climbs out the same way.
- [ ] **Big towns run lighter:** about 8-11 % less villager tick work, and about 10 % less vanilla entity work in a big town by day.

## Distant terrain (LOD)
- [ ] **Keeps its detail:** fly and walk around. The far field stays detailed instead of falling back to big blocks.
- [ ] **Far look:**
  - No more TV-static grain.
  - Far voxels show one stretched texture, not tiled grass.
  - Snowy far forests are white.
  - The first ring next to real chunks has real textures and no grain.
- [ ] **Cache:**
  - Reconnect to a server: the far field is back in about 11 s (was 21 s).
  - Client-built LOD is kept per server, seed and world.
  - A server world reset gets a fresh cache.
- [ ] **Launcher Terrain cache section:** cache sizes, Delete, and a prune after 30 days unused. Delete is greyed while the game runs.
- [ ] **One-time rebuild:** the first time you load a world in this build, the far terrain regenerates gradually. The old far terrain stays visible meanwhile.

## Graphics and client
- [ ] **Smooth Skies** (Graphics > Fog in game) works without LOD. At render distance 32+ there's no hard line across the sky above the horizon.
- [ ] **Render distance 80, camera still:** about 32 % less main-thread time.
- [ ] **Chat:**
  - Up/Down walks your sent messages and commands even with the suggestion list on.
  - Typing brings the list back.

## World Studio
- [ ] **Fly-through:**
  - A "Fly-through view distance" control in the Generate menu (3-80, saved).
  - It uses your normal client folder, so your settings stay.
- [ ] **Preview paused banner:** a problem anywhere in the draft shows "Preview paused: <problem> [Go to ...]" instead of a silent freeze.
- [ ] **Biome editor:**
  - A "Placed by" row (weight, % of land, Size, Go to placement).
  - A data box next to Top/Filler block: 3 with data 1 = Coarse Dirt.
- [ ] **Size:**
  - Clamped 0.25-4.
  - Its tip says bigger = fewer, larger patches.
  - It's greyed out where it has no effect.
- [ ] **Bug fixes:**
  - Water pool rows on your own biomes.
  - Trees on custom soil grow in the preview.
  - Oak leaves on other logs no longer decay.
  - Biome export includes its features.
  - Cave-band features generate.

## Known, not in this build
- Mason scaffolds left when a job is abandoned mid-pillar aren't cleaned up by another mason yet.
- HDR highlights: parked.
