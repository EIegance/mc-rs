# Enderman "stops chasing / wanders" playtest report (agent-enderman, 2026-11-11)

Finding: not a bug in the port and not DMD. No code change; tests only (`mc-core/src/world/enderman_reach_tests.rs`).

- `old_ai.rs` (findTarget stare, 64 range, `enderman_mob_tick`, `teleportTo(entity)` after 30 ticks > 16 away, look-teleport within 4) matches
  `EndermanEntity` / `PathFinderMobEntity.aiTick` of 1.6.4 line by line; `oracle_enderman` covers stare, teleport beside a player who left reach.
- Vanilla keeps `walkTarget` for lack of a path (nothing clears it). With no path (player in a 2-high space) the mob re-searches every tick,
  walks to the nearest node and stands (`super.aiTick()`: random turns). It teleports to the target only when > 16 away for 30 ticks, and
  teleports AWAY at random when the player looks at it from within 4 blocks. The "wandering" in the report is that, or the sun/rain/fire
  rule (`walkTarget = null` + random teleport), both vanilla.
- DMD: off = `dmd` None, no path of it runs. On: only a speed/damage modifier and the path range 16 + detection (never smaller); the stare
  target ignores detection; nothing drops the target. Tests run both.

Oracle trace (user's repro, 800 ticks, `ScenarioEnderlow` / `oracle_enderlow.rs`, original 1.6.4 jar vs port: every packet and every
entity's position / velocity / yaw bit-identical, DMD off): the angry enderman walks to the tunnel mouth (stops 0.3 block short of the roof
edge) and stands there facing the player; with the player > 16 away it teleports after ~30 ticks (`teleportTo(entity)`) ONTO THE TUNNEL
ROOF, walks along the roof and stands right above the player with its yaw spinning (~80 deg/tick: `lookAt` a target at zero horizontal
distance); with the player back near the mouth it walks along the roof again. That is the "strange" behaviour: vanilla, not a port bug.

Open (user's call, would be a new setting; superseded by the planned AI / pathing refresh inside DMD): an angry enderman that cannot path to its target (partial / no path) teleports
toward it within 16 blocks too (modern-like). Not done: vanilla is the reference.
