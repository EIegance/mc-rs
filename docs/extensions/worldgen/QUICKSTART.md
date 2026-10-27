# Quickstart: change the biome rarity of a world you already have

1. In the game: Options, Extensions, Gameplay: switch **World Generation** on (it shows up for worlds after a restart of the world list).
2. Close the world (it must not be open in the game). Title screen, Singleplayer, select the world, **Edit**.
3. Press **Enable custom world gen...**. A backup of the world folder is made first (a `.zip` next to the world, named
   `<world>-before-worldgen-<date>.zip`); keep it if you may want the old world back. The world keeps its height and all its chunks.
4. Start the **World Studio** (`mc-world-studio.exe`), **Open world ...**, pick the same folder under `saves/`. The Biomes page shows the
   world's config: change the rarity ("Biome rarity": weight per biome; Extreme Hills 4 = four times as common) and the size ("Biome
   size (zooms)": each zoom doubles the width). The seed map shows the result.
5. Press **Apply to this world** (needs the world closed). It stores your draft as a new version of the world's config and makes it the
   active one; "Active version N of M" shows it. Chunks that exist keep their terrain; chunks made from now on use the new config and
   blend into the old ones at the border (the seam is a few blocks, not a cliff).
6. Play the world in singleplayer as usual (a world with a `worldgen/` folder always plays with it, whatever the setting says).
7. Undo: World Studio, open the world again (closed), **Activate previous**. Chunks already made under the new config keep their
   terrain; only chunks made after it follow the old one.

Notes: only layered overworlds (not superflat); height stays 0..256 (the deep & tall upgrade is a separate, one-way button next to it).
