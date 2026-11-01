## D-pending: Backport - baby zombies drop and give experience (`bp_baby_zombies`)

- Setting: `bp_baby_zombies`, "Baby Zombie Drops", Backports > Gameplay, default on, launcher only (needs the `backports` master switch),
  server key `bp-baby-zombies` (`.integrated`). Server-only: no `MCRS|Ext` flag bit, so no wire change and no COMPAT bump.
- Affects baby `Loot::Zombie` (zombie, zombie villager) and baby `Loot::Pigman` only. Other babies keep 1.6.4's gate (animals give nothing).
- With the switch on, a baby zombie-type mob runs the adult death path: `living_drops`, the variant drops, `living_death_extras`
  (its own and picked-up equipment with the usual chances, the rare drop) and the experience at tick 20 when a player hit it.
  The death gate is the same `drops_as_adult` test in `living_die` and `living_tick_post_death_xp` (`crates/mc-core/src/bp_ext/baby.rs`).
- Experience: `(int)(base * 2.5)` on the mob's base value before the equipment bonus, so 5 becomes 12 (modern). The bonus
  (1 + nextInt(3) per unsure equipment piece) is added after, as for an adult.
- Content-pack experience tables (ST-6): the table's total is scaled by 2.5 as a whole, so its equipment bonus is scaled too.
  Vanilla 1.6.4 mobs use the code path, so this only matters for a pack's own table. Approximation, noted, not fixed.
- Picked-up items already drop like adults: `mob_loot_pickup` sets a drop chance of 2 (a sure drop) and that is unchanged.
- Switch off: no branch taken, no draw changed. Adult mobs are unchanged with the switch on.
