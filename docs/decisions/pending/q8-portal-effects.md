## D-pending: Q8 nether portal effects on the Rust client (portalTime, trigger sound, overlay, swirl)

**What.** The client's `InputClientPlayerEntity.mobTick` portal step is ported into `WalkClient::portal_tick`
(`crates/mc-core/src/world/walk.rs`), run right after the sprint timers and before the input, as in vanilla:
`lastPortalTime = portalTime`; `inPortal` (set by `PortalBlock.onEntityCollision` in the previous tick's move, which the
client body already runs through `player_drain_hazards`) -> `portalTime += 0.0125` (cap 1), `portal.trigger` once at
`portalTime == 0` with pitch `random.nextFloat() * 0.4F + 0.8F` from the player's own Random, the open screen closed
(`openScreen(null)`), `inPortal = false`; else Nausea with `duration > 60` -> `+= 0.006666667`; else `-= 0.05` floored at 0;
`portalCooldown--`. `portalTime` / `lastPortalTime` moved from `Game` into `WalkClient` (it also resets on respawn, as
the new `ClientPlayerEntity` of a dimension change does). The game plays the sound as a GUI sound
(`soundEngine.play`, `sound::with(.. play_gui)`) and sets `RemoteGame.close_screen` (the existing close path).
Before this the client only decayed the value (nothing ever raised it), so there was no sound, swirl or overlay.

**HUD.** `GameGui.render` skips the portal overlay while the player has Nausea (`!hasStatusEffect(NAUSEA)`): ported.
The swirl (`GameRenderer.setupCamera`) and the alpha (`renderPortalOverlay`) were already there; their arithmetic is now the
pure functions `portal_wobble` / `portal_overlay_alpha` in `game.rs` (unit-tested).

**Vanilla facts.**
- There is no `portal.travel` call anywhere in the 1.6.4 client (grep of `reference/src`): only `portal.trigger` (client
  player tick) and `portal.portal` (`PortalBlock.randomDisplayTick`, already ported with its particles in `particles/display.rs`).
  So no sound on arrival is vanilla.
- The creative/survival difference is on the server only (`getMaxNetherPortalTime`); the client overlay is the same for both.
- `Entity.baseTick`'s portal step does not run on the client (`!world.isMultiplayer`), so `inPortal` is cleared only by the
  client player's own step above.

**Evidence.** Client unit tests `survival::tests::portal_time_rises_in_a_portal_and_falls_out_of_it`,
`nausea_lifts_portal_time_while_it_lasts_more_than_sixty_ticks`, `standing_in_a_portal_block_counts_portal_time_up`.
GPU scenes `portal_overlay` (portal=0.5, anim 3) and `portal_full` (portal=1.0, anim 7), new scene key `portal=<f>`
(SceneShot.java pins `portalTime` / `lastPortalTime`; `worlds::SceneExtra.portal`): 0.000 % mismatch against the original.

**Alternatives.** Keeping the state in `Game` and ticking it in `remote.rs`: rejected, the random draw and the input order
belong inside the walk tick, where the unit tests can reach them.
