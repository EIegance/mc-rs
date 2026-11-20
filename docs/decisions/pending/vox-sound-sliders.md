# vox-sound-sliders (VOX-SND): Music & Sounds > Villager Sounds...

User 2026-11-19: 50 % door volume is still too loud; wants sliders for all the villager sounds.

Decisions (the spec did not settle them):
1. **Tag on the wire.** Packet 62 has only a name, so the server prefixes the sounds villagers cause: `vox:<kind>|<name>` (`mc-core/src/villager_sound.rs`,
   names interned). The client strips it, plays the plain name (same file / category / random draws) and multiplies the gain by the kind's slider.
   `mob.villager.*` (voices) and `bp.bell.*` (bell) need no tag. COMPAT 45 -> 46 (an older client does not know a tagged name and plays nothing).
2. **Doors.** The server now sends the villager door sound at vanilla's 1.0 (was 0.5, `VILLAGER_DOOR_VOLUME`); the Doors slider (default 25 %) is the
   only attenuation, so 100 % = vanilla's door. With the overhaul off, villagers' doors are vanilla's event 1003 (untagged, full volume), as before.
3. **Kinds.** Work: drop-off pop, fisher's cast / splash / bite, mason's scaffold gravel, farmer's harvest (world event 2001 carries bit 20 = villager).
   Guards: armour on / off (`mob.horse.armor`), the guard's bow. Bell: the bell and the celebrations' level-up chime. Voices: all `mob.villager.*`
   incl. chatter and the level-up show orb. Children: a baby villager's idle / hurt / death, tagged only with the overhaul on (the oracle compares the vanilla names; no other child play sound exists in the overhaul).
   A guard's weapon swing makes no sound in the game, so nothing is routed for it.
4. **Storage.** Six store keys `sound_villager_{voices,doors,bell,work,guards,children}` (View::Store, registry page `VillagerSounds`, parent Sounds,
   shown on Music & Sounds under "Villager Sounds..."); defaults 100, doors 25. Read every tick into the mix, so a move applies live.
Left as they were: a sapper's gravel (hostile), barrel sounds (player-driven).
