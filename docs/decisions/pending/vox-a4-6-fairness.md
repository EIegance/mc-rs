# VOX A4-6: multiplayer fairness (bell, spawn bed)

Decisions made here (the proposal left the details open):

- **Who calls the bell.** Members and Kings of the village (`ledger::role_of != Stranger`), not "reputation holders" (the proposal says members and Kings; a
  reputation list would need a second roster). A stranger's ring is the sound only: no alarm look, no gather. A village without a Ledger answers anyone
  (it has no members to tell apart); a ring with no known ringer counts as a member's. The village is the one whose centre the bell is nearest to.
- **No new key.** The rule is part of Village Life (`vox_village_life`, which already gates what a ring does); with the overhaul off the bell is the
  sound only, as before. A switch `bell.members-only` is a registry row away if the user wants strangers to be able to call.
- **Spawn bed.** A bed is a player's spawn bed when its head (or foot) cell is the `SpawnX/Y/Z` of an online player of the world (read every 100 ticks,
  plus at once when a player wakes in a bed) or of a saved player (the server reads `players/*.dat` at the first tick and every 1200 ticks and pushes it with
  `World::vox_set_saved_spawns`). Such a bed is dropped from every POI bed query (claims, moving, barracks billets, breeding) and counts as claimed, so a
  villager that held it lets it go at its next claim pass (every `jobs.claim-interval` ticks). Beds in other dimensions' worlds are not looked at (VOX runs in
  the overworld only); a player in the Nether keeps the protection through his saved file.
- Gap: a spawn point set and not yet saved for a player who is in another dimension protects the bed only after the next save of his file.
