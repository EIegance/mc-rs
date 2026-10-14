# D184 brief: dyeing sheep, leads / name tags, explosions hurting mobs (research only, not started)

Panic sites: `combat.rs` ~271 (dye a sheep), ~221 (lead / name tag on a mob), `explosion.rs` ~302 (an explosion hurting a mob), ~736 (rays through unported block classes).
- Explosions on mobs first: `World::pathmob_take_damage_src` (`golems.rs` ~238) already handles zombie, skeleton, spider, silverfish, witch, creeper, blaze, animals, ocelot but needs an `Attacker`; add an optional attacker. `MonsterEntity.takeDamage` sets `walkTarget = source.getAttacker()` unless self, so no attacker -> None (the Blaze arm already does). Overrides still needed: slime, magma cube, ghast, villager, golems, wolf, horse, bat, squid. Player-lit TNT passes the igniter as a player attacker (kill credit: `attacking_player`, `player_hit_timer`); the Creeper / Ghast arms assert `igniter_pos.is_none()`. Drops / knockback / sounds exist in `mobs.rs` (`living_take_damage_from`, `living_die`); wolf / horse are special-cased in `combat.rs` ~95-115.
- Dye: colour in `Loot::Sheep { sheared, color }`; check `DyeItem.useOnEntity` (`15 - damage`, not sheared), stack shrinks except creative.
- Name tag: custom-name data watcher entries, `CustomNameVisible`, persistence; the scenario needs a named stack.
- Leash last: a `LeashKnot` entity (server + client `=> return` arm), the leash physics, attach packet 39 (leash flag 1), NBT `Leash` / `Leashed` (`entity_nbt.rs` ~634).
Planned scenarios: `ScenarioDye`, `ScenarioExplodeMobs`, lead and name-tag scenarios.
