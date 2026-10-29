# ST-5 entity variants, spawns, textures: decisions taken without the user (2026-10-28)

- **Data**: `mc_content::entities` (types, base-mob table with sheet shapes and vanilla numbers, 1.6.4 sound list), game side `mc_core::variants`
  (table built from the packs) and `mc_core::world::variants` (apply, spawn, drops, NBT, `/summon`). A mob keeps `LivingBase::variant`, an
  `Arc<VariantTag>`; NBT string `McsVariant` = `pack_id:name`. A pack that is gone: the tag stays, inert (`active` false), the variant's
  modifiers (own UUIDs, operation 2 / knockback operation 0) are taken off on load; the pack back restores it.
- **Spawn rules** live in `spawns.json` (one file per pack), not in the entity file: one table in the Studio. A rule *adds* the variant to the vanilla
  list of the biome (weight, group size); it never replaces a vanilla entry. The variant is picked through the normal spawner (same caps, same
  light / floor rules of the base mob, same draws as a vanilla pick). No rules / no variants = no code path (`World::variants` is `None`).
- **Group size** is one number: the most of this kind one spawn group makes (replaces the vanilla "4 per chunk" limit for that pick). Min group size
  is not used (the natural spawner never reads it). Variants do not spawn at chunk generation (animals in fresh chunks), from spawner blocks or from
  spawn eggs; `/summon` is the way to place one by hand. No spawn eggs for variants.
- **Biomes** in a rule: the band biome of the cell where there is one, else the column biome (the rule's list means "any of these"). **Light** is the
  block light at the spot (`getRawBrightness`), **time** day = `ambient_darkness < 4`.
- **AI presets**: Passive empties the goal-AI target selector (old-AI mobs: spiders, silverfish, blaze, enderman ... never find a target);
  Neutral keeps only the revenge goal (old-AI mobs never look for one; zombie pigmen are neutral already and keep their own anger). "Hostile" for a
  passive base is not done (it would need a melee attack goal the base does not have). Daylight burning is a toggle for any mob that ticks like a
  monster.
- **Sounds** come from a fixed list of 1.6.4 names (`mc_content::entities::SOUNDS`); `none` silences. The idle sound replaces the base's choice and
  gives a creeper / slime one; hurt / death replace `hurt_sound` / `death_sound`.
- **Drops**: item id + damage, count range, chance; in addition to or instead of the base mob's. Rolled with the mob's own Random (no draw for a certain
  drop or a fixed count). No looting, no loot tables (ST-6). A baby mob drops nothing, as in vanilla.
- **Scale**: size and render scale, set at spawn and on load, kept when a baby grows (`set_breeding_age`). Slimes and magma cubes keep their own sizes
  (their size is drawn at random after the spawn). The nameplate and the shadow follow the hitbox.
- **Wire**: the key goes in synced data slot 30 (a string) of the mob's metadata, only for an active variant; vanilla clients ignore the slot. The
  client reads it in `kv_of`, builds the mob with the variant's tag and size, and draws it with the texture / scale of its synced pack
  (`content_entities`, texture key `content:<key>:<hash of the PNG>`, so a changed texture is a new texture). A mob whose pack did not arrive is
  drawn as the base mob. Both renderers share the entity draw code, so the bind and the scale are in both.
- **Studio**: the three pages are not ST-1 schema rows (the row widget is bound to the config schema, as ST-4 found); each control has a tooltip.
  **No model turntable**: the model code is the game client's and is not linked into the Studio, so the Entities page shows the texture sheet
  magnified (pixel-exact). A texture of the wrong shape for its base is allowed with a warning (it would look scrambled); the pack only requires
  PNG and 256 x 256 at most.
- **Live publish**: variants and rules take effect for mobs that spawn or load from then on (`Host::apply_variants` after a publish / removal);
  textures and new variants reach clients after they rejoin (the pack sync is at join), as the plan says.
- Not done: spawn at chunk generation, spawn eggs, a variant of the ender dragon / wither, custom sound files, per-variant loot tables (ST-6),
  "hostile" AI for passive bases.
