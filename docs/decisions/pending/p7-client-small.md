## D-pending: P7 client small items: mount hint, furnace cart smoke, creative food

What. Three client-side fixes from playtest 7 (build 0.6.0):

1. **Mount hint** (`mount.onboard`). `ClientNetworkHandler.handleAttachEntity` calls `setOverlayMessage("Press LSHIFT to dismount", false)`:
   the overlay above the hotbar (white, not tinted, 60 ticks, faded over the last 20). The port showed it on a red line (0xFF8080)
   through `Game::say`, a sandbox line that also carried the death message and the screenshot answer. The hint now goes to
   `SandboxPlayer::set_overlay_message`. Gated like vanilla: only the first mount (`vehicle == null`) and only for a vehicle the
   client has (`var3 != null`).
2. **Red line removed.** Vanilla draws no red text above the hotbar. The death message and the screenshot answer now go to the
   chat (`addMessage`); `MessageLine` is gone (`message_line.rs` keeps the Q23 stderr diagnostics). Other red text (grep
   `0xFF0000`, `§c`, "red"): none drawn.
3. **Furnace minecart smoke.** `FurnaceMinecartEntity.tick` runs on the client. Its fuel is never synced: the client's copy gets
   3600 ticks only from its own player's click with coal (`interact`, `ClientPlayerInteractionManager.interactEntity` runs
   `player.interact(target)` locally too). `client_interact` adds it; the client tick then burns it down, `setLit(fuel > 0)`,
   `isLit()` reads it back, and a lit cart draws `nextInt(4)` each tick and spawns `largesmoke` at (x, y + 0.8, z) when the draw is 0.
   Consequence (vanilla, kept): another player's client never shows a cart's smoke (its fuel is 0 there, so `setLit(false)` runs
   before `isLit()`), and the fuelling player sees it only on their own copy.
4. **Creative food.** `canEat(alwaysEdible)` (`!abilities.invulnerable`) already gated the start. Leaking: (a) `timed`, the
   `stopUsingHand` flag, was set for any food, so releasing the button sent a dig-5 vanilla does not send; (b) the hand drop
   (`onItemUsed`) ran for every in-air use, but vanilla calls it only when `useItem` returns true, i.e. `startUsing` handed back
   another stack. Food returns the same stack, so eating never drops the hand (survival food changed too, to vanilla). `timed`
   is now `start.is_some()` (a bow with no arrow likewise).

Alternatives. Keep the red line and move only the mount text: rejected, the line is not vanilla. Smoke for every cart on
every client: rejected, vanilla's client never does it (see 3). Hand drop: done for food; milk, drinks, swords, rods and snowballs
also return the same stack, so vanilla never drops the hand for them either (open, see the report).

Evidence. Client crate tests (release, 626 passed, 0 failed; `mc-server` 615 passed, 0 failed; clippy OK):
- `a_fuelled_furnace_cart_puffs_largesmoke_at_the_rate_of_its_random`: unfuelled and a stick give nothing; coal gives 3600 ticks;
  the puffs over the whole burn equal the draws of a Random of the same seed that are 0 (lit ticks only).
- `a_creative_player_starts_no_use_of_food`: `food_use_timer` is None for invulnerable, Some(32) when hungry or always edible.
- `the_mount_hint_is_the_overlay_message_for_60_ticks`, `the_mount_hint_is_due_once_for_a_known_vehicle`: text from `mount.onboard`,
  white, cooldown 60, still shown on tick 59, gone on 60; due only for a first mount on a known vehicle.
- `eating_does_not_drop_the_hand`.
Mutants (`mutgen --max 30` on the commit, `remote.py mutate ... --testpar "-p client"`, one worker): 16 killed, 11 survived, 3 not
viable. Survivors, all explained: 0 and 12 (the death message's stderr line; the screenshot's chat line in `main.rs`, the GPU path
with no unit test); 6, 10, 11, 25, 27 (test-line mutants whose expected value is the same under the mutant); 15 and 16 (the reset
of `push_x` / `push_z`: server physics fields, which a multiplayer client never reads); 21 and 22 (test-only deletions: the
unfuelled puff count and the stick click). Open: the coal-id check in `client_interact` has no mutant in the 30 generated (a
`--max 60` run would add one).
Not oracle-proved (client particles and the hand are not in the packet log): the reading rests on the reference source.
