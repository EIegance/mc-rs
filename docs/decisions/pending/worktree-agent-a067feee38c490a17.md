## D-pending: Playtest 7 client small items (P7-7..P7-11)

**What.** Four of the five items changed the client; one (P7-7) and two halves of one (P7-9 name tag, P7-10 front view) were checked
against the reference and left as they are.

- P7-11 fixed: `Game::break_block` (left press) runs only when the body is not using an item (`attack_click_runs`), as
  `Minecraft.runTick` drops the attack clicks while `player.hasItemInUse()`. The held button's `handleMouseDown` tick still mines
  (not gated in vanilla).
- P7-8 fixed: `SleepScreen` wraps a full `ChatScreen` (`SleepingChatScreen extends ChatScreen`). Enter sends the trimmed line
  (not into the history) and keeps the screen open; Escape and "Leave Bed" still wake.
- P7-9 (XP bar) fixed: `gui::fill` in the sleep fade leaves its black-blue GL colour current; `GameGui.render` resets it with
  `glColor4f(1,1,1,1)` before the XP bar. The port now resets it at the same point.
- P7-9 (name tag) not changed: `name_tag_plan` already has the sleeper's `dy - 1.5` and the bed-sized `height` 0.2 of
  `LivingEntityRenderer.renderNameTag`; the own body is drawn as the camera entity, so its tag is suppressed (vanilla
  `shouldRenderNameTag`: `entity != dispatcher.camera`, and `Minecraft.camera` is always the player).
- P7-7 not changed: `Event::Health` already follows `LocalClientPlayerEntity.damageTo` / `InputClientPlayerEntity.damageTo`
  (the hurt timer only on a decrease, the first packet silent). A shake on regeneration is most likely vanilla: the client also
  runs `StatusEffect.apply` (regeneration heals the local body), so a server packet that trails it reads as a decrease.
- P7-10 not changed: the reference's `EntityRenderDispatcher.prepare` adds 180 to the yaw in the front view and leaves the pitch.
  The task's "playerViewX negated" is not in this reference; the port matches the reference (`billboard_angles`). The camera
  itself is mirrored in pitch (`GameRenderer` uses `pitch + 180`), so a vertical tilt of far name tags in the front view is
  expected vanilla behaviour.

**Why.** Vanilla first. The reference (decompiled 1.6.4) is the oracle; a fix that departs from it needs a probe.

**Alternatives.** P7-10: negate the billboard pitch in the front view (not vanilla 1.6.4 by this reference). P7-7: suppress the
decrease after a regen tick (not vanilla). Both rejected.

**Evidence.** `attack_click_tests::eating_or_drinking_drops_the_left_click` passes (release, aws). Full `-p client --no-doc`:
884 passed, 0 failed. Clippy OK. P7-8 and P7-9 (XP bar) have no unit test: the chat helper and the GL colour are not reachable
without a `Ctx` / GL context; a playtest or screenshot comparison is the check.

**Open.** Confirm on screenshots 7-9 whether the own tag is the one drawn under the ground (not the camera entity) and whether the
front-view tags tilt vertically or turn sideways. A probe (original client, F5 front view) would settle P7-10.
