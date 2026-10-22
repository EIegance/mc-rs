## D-pending: Entity metadata (DataWatcher) coverage of the Rust client

**What.** Audit of every `DataWatcher` index vanilla 1.6.4 registers (every `syncedData.register` / `add` in `reference/`, and every getter / setter that reads them) against what
the vanilla client does with it and what the Rust client does with packet 40 / the data of packets 20, 24 (`net_client/mod.rs` case 40,
`net_client/entities.rs` `kv_of` / `merge` / `apply_in_place` / `tick_body`, `scene_entities.rs` `pin`, `entity_render.rs`, own entity:
`game/remote.rs`). A mob's data is kept in `RemoteEntity.data` and the entity is rebuilt from it (`kv_of` -> `make` + `pin`); some
entities are updated in place (`apply_in_place`).
Status: **ok** = read and used as vanilla; **fixed** = gap found here (commit named); **n/a** = vanilla's client does not read it.

### Entity / LivingEntity / MobEntity / PassiveEntity
| Entity | Idx | Vanilla client use | Rust status | Impact |
|---|---|---|---|---|
| all | 0 b0 burning | `isOnFire` (timer is 0 on a client): flame overlay, enderman teleports when burning | ok (`onfire` -> timer 1; arrows, TNT: `fire_flag`); **fixed**: boat and minecart ignored it (`apply_in_place`) | low (boat/cart in lava) |
| all | 0 b1 sneaking | pose, dimmed name tag, ocelot crouch | ok (players, ocelot) | none |
| all | 0 b2 | not read (`isRiding` is `vehicle != null`) | n/a | none |
| all | 0 b3 sprinting | sprint particles (remote players), ocelot pose | ok | none |
| players | 0 b4 using item | `RemoteClientPlayerEntity.tick`: bow draw / block / eat poses, `onConsumeItem(stack, 5)` bits every 4th tick of the last 25 | pose ok; **fixed** bits (remote and own body threw no `iconcrack_<id>`; own: 5 per bite, 16 on status 9) | **medium**: eating is constant in play |
| all | 0 b5 invisible | renderers skip / ghost, shadow, hand | ok (own and others) | none |
| all | 1 air | HUD bubbles of the own player (`getAir`); nothing else reads it | **fixed** own: the body ran its own count (Respiration rolls differ from the server's) and never took the server's | low-medium |
| living | 6 health | death animation, HUD hearts, boss bar (dragon, wither), wolf tail | ok (kv `health`; boss in place) | none |
| living | 7 / 8 potion colour, ambient | `tickStatusEffects` on a client: `mobSpell` / `mobSpellAmbient` swirls | ok (tick), own via packet 41 + 40 | none |
| living | 9 stuck arrows | `renderStuckArrows` | ok (others: kv `stuck`; own: `SelfArrows`) | none |
| mob | 10 / 11 name, visible | name tag (`custom_name_visible` or looked at) | ok (kv `cname`, `cnamevisible`; wither/dragon in place) | none |
| ageable | 12 age | baby scale, shadow, zombie baby is byte 12 of the zombie | ok (all animals, villager, horse foal scale) | none |

### Mobs
| Entity | Idx | Vanilla client use | Rust status | Impact |
|---|---|---|---|---|
| creeper | 16 state, 17 powered | fuse runs with the state (swell, flash), charged layer | ok | none |
| wolf | 16 flags (sit, angry, tame) | sit pose, angry eyes, tame texture | ok | none |
| wolf | 17 owner | not read on a client | n/a | none |
| wolf | 18 health, 19 begging, 20 collar | tail angle, head tilt, collar colour | ok | none |
| ocelot | 16 flags, 18 variant | sit pose, texture | ok | none |
| sheep | 16 colour + sheared | fleece colour, no fleece layer | ok | none |
| pig | 16 saddle | saddle layer | ok | none |
| horse | 16 flags | saddle, chest, rearing, eating-grass, mouth animations | ok (`HorseState.flags`) | none |
| horse | 19 type, 20 variant, 22 armour | model, coat + markings, armour layer | ok | none |
| horse | 21 owner name | not read | n/a | none |
| villager | 16 profession | texture | ok | none |
| iron golem | 16 player-created | not read (server AI / loot) | n/a | none |
| enderman | 16 / 17 block + data, 18 angry | held block, open mouth, shaking; a client calms the flag by itself | ok (the local copy is written back) | none |
| skeleton | 13 type | wither skeleton model, texture, size | ok | none |
| zombie / pigman | 12 baby, 13 villager, 14 converting | scale, texture, converting shake | ok | none |
| slime / magma cube | 16 size | scale, box (`setSize` every tick on a client) | ok | none |
| ghast 16, blaze 16 | charging / fire | texture / flames | ok | none |
| spider 16 | climbing | `isClimbing` (physics), no model change | ok | none |
| bat 16 | roosting | pose, hang | ok | none |
| witch 21 | aggressive | not read (server drinking AI); the held potion is equipment | n/a | none |
| wither | 17-19 head targets, 20 invulnerable | side heads look at targets, armour + scale while summoned | ok (`apply_in_place`) | none |
| ender dragon | none registered | boss bar by health (6) | ok | none |

### Objects
| Entity | Idx | Vanilla client use | Rust status | Impact |
|---|---|---|---|---|
| item 10 | stack | model, count | ok (hidden until it arrives) | none |
| item frame 2 / 3 | item, rotation | model | ok | none |
| arrow 16 | critical | crit trail | ok | none |
| fireworks 8 | item | explosion particles on status 17 | ok | none |
| wither skull 10 | charged | blue texture | ok | none |
| ender crystal 8 | countdown | not read | n/a | none |
| minecart 17-19 | shake timer, direction, damage | shake | ok | none |
| minecart 20-22 | display block, offset, flag | custom block in the cart | ok | none |
| furnace cart 16 | lit | the client's tick overwrites it with its own fuel (0): never lit, vanilla bug kept | ok | none |
| boat 17-19 | shake | shake | ok | none |
| xp orb, bobber, fireballs | none | | n/a | none |

### Players (own and others)
| Entity | Idx | Vanilla client use | Rust status | Impact |
|---|---|---|---|---|
| player | 16 hides cape (bit 1) | cape, and the `Dinnerbone` / `Grumm` flip is skipped when the cape is hidden | **fixed**: others and the own body never read it (the Rust client draws no capes from a skin server, so only the flip rule differed) | none |
| player | 17 absorption | absorption hearts (`GameGui`) | **fixed** own: hearts kept their effect value after the server's absorption took damage | **medium** (golden apples) |
| player | 18 score | death screen "Score: N" | **fixed** own: always 0 | **medium** (every death) |

### Rebuild losses found while auditing (a data packet rebuilds the body from the data)
A **sleeping** remote player got up (bed, 0.2 box, eyes) and an **angler** lost its cast line (`fish_hook`) when any data packet came
(potion colour, burning, sprint): **fixed**, both kept from the old body.

### Evidence
Tests (`crates/client`): `net_client::data_audit_tests::*` (cape bit, sleeper, boat + cart fire, remote eating, angler),
`net_client::tests::the_own_player_gets_air_flags_absorption_and_score_by_the_synced_data` (integrated server, packet 40 end to end:
absorption, score, flags, air counting down under water), `game::remote::tests::the_synced_data_of_the_own_entity_reaches_the_body`,
`game::audio::tests::a_bite_throws_iconcrack_bits_from_the_mouth` (own body: 5 per bite on ticks 8, 12 ... 36, 16 on status 9, none for a
drink). All fail without their fix (checked for the sleeper). The eating bits are a transcription of `PlayerEntity.onConsumeItem` +
`Vec3d.rotateX/Y` (draw order kept: the draws were already there; server worlds spawn nothing); no original-client scene covers
`onConsumeItem`, so the positions are tested for geometry, not diffed against the jar.

### Left
- `onBrokenItem` (tool break) throws 5 `iconcrack` too and has the same missing spawn (noted in p7-5-mp-sounds; the draws exist).
- `apply_in_place` entities (dragon, wither) ignore flag 5 (invisible) and potion data of the rebuild path: no way to see a difference in play.
- A remote player's `Random` is reseeded by a rebuild (only its sprint-particle and bite draws use it).
- A mob burning in water: the client's tick puts the timer out where vanilla keeps the flag until the server's packet (<= 2 ticks).
