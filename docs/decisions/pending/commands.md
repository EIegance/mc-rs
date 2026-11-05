# COMMANDS (modern_commands): decisions made without the user

- Ids vs names: a number is always the id (tried first), so `/give p 5:2` still means id 5 damage 2; a name that is not a number goes to the name tables.
  The tables are 1.6.4's display names in snake case (the loot-table names of `mc_content::item_names`) plus a list of modern spellings (`oak_planks`,
  `cooked_beef`, `leather_helmet`, `iron_block` ...). Modern names that 1.6.4 has no item for (e.g. `iron_nugget`) are unknown.
- `/summon` keeps the content-pack form (`pack:name`); with the switch on a name without a pack that is no entity is an error, not a variant lookup.
- Mobs summoned without NBT are initialized as spawn eggs do (equipment, colour); with NBT they are not (modern behaviour).
- `NoAI`, `Silent`, `NoGravity`: 1.6.4 entities have no such flags, so the tags are accepted and ignored. Not added (would be a gameplay extension of its own).
- `/locate` radius: 100 chunks for structures, 2048 blocks for biomes (cost: a few ms to under a second on the tick thread). No locator for the structures of
  content packs (ST-4) and no locator for ocean-only things 1.6.4 lacks (monuments, ruins).
- `/locate` prints plain text with a `/tp @s X ~ Z` hint; no click events in 1.6.4 chat.
- `/fill` and `/clone` limit: 32768 blocks (modern's). `destroy` mode = replace (no drops); `/clone ... filtered` not implemented.
- `/kill <target>` needs level 2 (modern); `/kill` alone stays level 0 (vanilla). `@e` without `type` skips players.
- `/help` and the first-word completion: the new commands are not in `/help` (like `/setworldspawn`), but are completed while the switch is on.
- No COMPAT bump: no new id, packet or world format.
