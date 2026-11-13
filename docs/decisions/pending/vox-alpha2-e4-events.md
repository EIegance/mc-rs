# VOX alpha 2, E4 (events, tiers, shows, clothing): decisions

- **Effects at the dawn, shows by the player.** The feast (25 % of the bell chest food, last slots first; ATE flag on every villager of the village; leisure +3 from
  the feast evening for 2 days), the festival (`extra_rare`, streak reset) and the funeral's cleric day apply when the director picks the event at the dawn, whether
  or not a player is near. The show (walk to the bell, activity, tolls, rockets) runs only with a player within `events.show-range` of the bell. The funeral's
  cleric day: with nobody near, a cleric of the village gives it at once; with a player near, the cleric has to reach the bell.
- **Funeral detection.** `funeral_due` is derived at the dawn from a mourning entry opened in the last day (no edit of the death hook); a per-village stamp
  stops a second funeral for the same death. A guard's half entry also gives a funeral.
- **Tier-down is one step** per `tier.down-dawns` dawns below (City -> Town -> Village), not a drop to the raw tier. A Town needs the Ledger, a City does not.
- **Festival** window 5500-11500 (long gather, rockets from 11000); feast 11000-13500 (rockets from 12500); funeral and promotion at the gather 9000-11000.
- **Alarm.** Looked at every 20 ticks at night (13000-23500) from the villagers' schedule pick, and at a siege start, only with a player near the bell; the ringer
  is identified by its bed (a villager without one never rings). Everyone else goes to bed early. Guards converging (garrison, billeted) is NOT done (E1's pick).
- **Bell sound.** 1.6.4 has no bell sound: `note.pling` (pitch 0.5 toll, 0.9 ring) as a placeholder; the client package may swap the name.
- **Clothing** uses the mob's natural armour (`LivingBase.armor`, adds to a guard's gear) and a fixed-id max health modifier on non-guards. A guard's max health is
  set by `gear.rs` from its level every dawn: integration must add `clothing::health_bonus(cfg, clothing_level)` to `health_of` there (not done: E2's file).
- **`extra_rare` consumer** (the offer re-roll drawing the rare roll twice) is not wired: `happiness::rare_chance_festival(h, extra_rare, cfg)` is the formula,
  `trade.rs` / `RollCtx` must call it (E2 owns `trade.rs`).
- **Schedule contract changed in `show.rs` (E4's file):** the schedule now clears MOURN / CELEBRATE / RING (it did not overwrite any event activity before, so a
  villager kept mourning after the funeral); MARCH / THROW / SURRENDER stay protected. A nitwit at the gather shows SIT. One hook line in `eval.rs`
  (`tick_held`, every 10 ticks) draws the held item of the work show; that file is E0's.
- **Promotion** shows only the levelup sound and one rocket at the bell; the patrol lining up needs E1's guard pick.
