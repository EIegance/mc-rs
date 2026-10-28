# WG-F5 packs: decisions (builder, 2026-10-28)

Format and behaviour: `docs/extensions/worldgen/PACKS.md`. Choices the spec did not settle:

1. **Id mapping**: a name the world has keeps its id; a new name keeps the pack's id if the world does not use it, else the lowest free id
   from 40 (the spec said "next free id from 40"; keeping a free id makes export -> import into a fresh world the identity, so the hash survives).
2. **`biomes.json` is an index**, not a second copy of the definitions: the full definitions are `config.json`'s `band_biomes`; the two must agree.
3. **Hash mismatch is a warning**, not an error (a hand-edited config.json inside the zip still imports; the summary notes it).
4. **No export time** in the manifest, so the zip is deterministic; `created_by` is the app + version text.
5. **Import never writes a world by itself**: it loads the remapped config into the Studio editor as one undoable step; "Apply to this world"
   (existing path, its own checks) does the write. Backup: "Apply" never made one (only "Enable" and "Upgrade" do), so none was added here.
6. **The old "Open pack / Save pack" (plain config JSON) buttons stay** as they are; the new `.mcwg` buttons are "Export pack ..." / "Import pack ...".
   The word "pack" now means two things in the Studio; renaming the JSON ones ("Open config", "Save config") is the user's call.
7. **New-world presets**: no presets folder existed, so `<game folder>/worldgen-packs/*.mcwg` is new (client Create World only, valid packs
   only, extension on). Preset id `pack:<path>` is understood by `worldgen_ext::initial_config`. The **server** (`worldgen-preset` in
   server.properties) is a fixed choice list in the registry and was NOT extended; a server owner can import a pack with the Studio instead.
8. A pack's own ids are kept for a NEW world (it has no custom biomes yet); a world gets remapped ids only through Studio import.
9. Limits: 16 MiB pack, 32 entries, config 8 MiB, preview 1024 x 1024 and 4 MiB; text fields 64 / 64 / 2000 characters.

Open: pack format migrations (`pack_format` 2+) have no mechanism yet (format 1 only); previews are the map as drawn (partial while it renders).
