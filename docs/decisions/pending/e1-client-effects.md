## D-pending: the client handles packets 41 / 42 / 44 and the potion swirl (E1)

What: the Rust client now reads `EntityStatusEffect` (41), `EntityRemoveStatusEffect` (42), `EntityAttributes` (44) and the potion data (40, ids 7 / 8) of the
player's own entity, as `ClientNetworkHandler.handleEntityStatusEffect` / `handleEntityRemoveStatusEffect` / `handleEntityAttributes` do.
- 41: `addStatusEffect(new StatusEffectInstance(effect, duration, amplifier))` on the body (`LivingBase::client_add_effect`: an instance present is combined, a new
  one stored, `effectsChanged`; no attribute modifier - `onStatusEffectApplied` adds them only when `!world.isMultiplayer`). `setPermanent(duration == 32767)` is
  `EffectInstance::permanent` (set once, `combine` keeps it); the inventory's effect list shows `**:**` for it.
- 42: `removeEffect(id)`, the bare map removal (`client_remove_effect`).
- 44: the movement speed modifiers replace `speed_mods` of the body (`apply_attributes`; the base is the walk speed again every tick, `PlayerEntity` line 400),
  max health = base + modifiers, attack damage modifiers. Speed / slowness / sprint therefore reach the client's prediction (`walk_attribute`, the FOV
  `adjusted_movement_speed`) from the server's snapshot, and the local sprint modifier is replaced by the server's (as in vanilla).
- the tick: `World::player_tick_effects` with `is_multiplayer` (`client_player_tick_effects`): durations count down, nothing is removed (packet 42 does), `apply`
  is nothing (the local player's heal / damage are empty), a multiple of 600 sets `effectsChanged`; the swirl (`mobSpell` / `mobSpellAmbient`, colour from the
  synced data 7, flag 8) goes to `World::client_particles`. Other entities: `LivingBase::potion_swirl` from their synced data in `Entities::tick_entity`.
- jump boost: `LivingEntity.jump` adds `(amplifier + 1) * 0.1F` (the mob/player tick had "no jump boost": a gap on the server for a zombie with `/effect` too).
- Blindness: the fog colour (`getFogSize` factor) and the fog distance of `setupFog` (5 blocks), and no sprint start (`InputClientPlayerEntity.mobTick`); pixel scenes `blind_200` / `blind_10`.
- haste / mining fatigue dig speed and night vision already read the body's effects; with the effects now present they act.
Why: playtest 2 (P20 beacon): the server applied the effect, the client dropped the packets (no speed, no list, no swirl, rubber-banding with Speed).
Not done: effects / attributes of OTHER entities (no list on this side: only their synced swirl colour), night vision beyond what existed,
`Potion.getIconIndex` unchanged, the invisible flag of the own body (data 0 bit 5).
Alternatives: keep server semantics in `player_tick_effects` for the client (removes at 0, heals, hurts the client copy: wrong); a second effect list on the shared
`SandboxPlayer` (the body is the one the walk reads).
Evidence: unit tests `the_effect_packets_of_the_own_player_become_events` (integrated server, `/effect`: 41, 44 with the modifier, 40 colour, 42 + the empty 44),
`the_effect_packets_store_and_remove_without_modifiers`, `the_attribute_packet_sets_the_speed_and_the_health_of_the_body`,
`a_client_body_counts_effects_down_without_removing_or_hurting`, `jump_boost_lifts_the_jump`, `effect_tests::durations`; pixel scene `inv_effects` (original
client with `inveffects=1:1,5:2,8:3,10:0`, permanent) and `blind_200` / `blind_10`: 0.000 % mismatch; full `screens.py all`: 167 of 171 identical, the 4 others are `leaves_big*` (0.004 %, a few pixels of leaf shading, no relation); live `check_playtest2.py --only beacon`: `fx=1:0:177`, `spd=0.12` (walk speed + 20 %);
mutants `tests/mutants/e1_client_effects.py`.
