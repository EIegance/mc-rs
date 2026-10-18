## D-pending: S5 enchantment effects (looting, respiration, bane) and villager trades verified

**What.** The 1.6.4 enchantment effects were audited against the vanilla call sites (`EnchantmentHelper.*` users in `reference/`). Two were
silently ignored and are now ported; the rest were already ported and tested; the villager trade tables of professions 1, 2, 4 are verified.

| Enchantment (id) | Vanilla effect (1.6.4) | Port | Test |
|---|---|---|---|
| Looting (21) | `LivingEntity.die`: `getLootingModifier(player attacker)` -> `dropItems(hit, L)` (per mob `+ nextInt(L + 1)` / `nextInt(n + L)`), `dropEquipment` (`nextFloat() - L * 0.01F < chance`), rare drop `nextInt(200) - L < 5` | NEW: `Attacker.looting` (held stack of the player attacker: melee, arrow shooter, thorns, TNT igniter, potion / fireball owner), `living_drops`, `living_drop_equipment`, `living_die` (`mobs.rs`) | `oracle_looting` (worldlooting0..3: 34 kinds / variants, 6 equipped zombies, pinned rare drops, 4 arrow kills) |
| Respiration (5) | `updateBreathUnderwater`: `level > 0 && nextInt(level + 1) > 0` keeps the air; level = highest over `getEquipment()` (a player: the armour; a mob: its five slots, hand included) | NEW: `protection::update_breath_underwater` (player `hazards.rs`, mob `mobs.rs`) | `oracle_respiration` (levels 0-3, boots, + Water Breathing) |
| Aqua Affinity (6) | mining speed /5 under water unless any worn piece has it | was ported (`mining.rs`) | `oracle_respiration` (dirt dug with and without) |
| Bane of Arthropods (18), Smite (17), Sharpness (16) | damage only (`level * 2.5F` / `1.25F`); 1.6.4 has NO slowness on bane | was ported (`ench_extra_damage`) | `oracle_bane` (0-5 on spider, cave spider, silverfish; zombie; smite on a spider) |
| Protection types (0-4), Feather Falling | `modifyProtection` (static Random), fire timer, blast push | ported (D197) | existing |
| Thorns (7), Knockback (19), Fire Aspect (20), Efficiency (32), Silk Touch (33), Unbreaking (34), Fortune (35), Power / Punch / Flame / Infinity (48-51) | as in vanilla | ported | existing |

**Trades.** `oracle_trade2` (worldtrade2): eight villagers in a pen (librarian, priest, butcher twice, two children): each opened three times,
every offer paid for and shift-clicked three times (uses run out, the level-up adds an offer), `MC|TrList` / `MC|TrSel` bytes, both
connections, every entity. No difference in the table code (`world/trade.rs`). One test-harness fact found: `VillagerEntity.writeCustomNbt`
(the probe's per-tick `enbt`) renames the tags of the offers' stacks to "tag", which lengthens an enchanted book sent in the result slot
(`NbtCompound` name): `touch_listed_tags` now renames the villagers' offers and an open trade menu's copy.

**Why / alternatives.** Looting is carried on `Attacker` (a snapshot made where the attacker is known) rather than looked up at `die()`:
the attacking player is out of the entity map while its packet is handled. A player who left the world (`removed_positions`) counts as
looting 0 (vanilla reads the departed player's last held stack; not reproduced, no probe).

**Evidence.** oracle_looting0-3 (3260 ticks each), oracle_respiration (914), oracle_bane (670), oracle_trade2 (1388): identical.
