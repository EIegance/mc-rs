# Backports BP-2 (Building): choices made

Spec: `docs/extensions/backports/PLAN.md` items 8-13 and the user answers (1, 7, 11, 14). Code: `mc-core/src/bp_ext/{building,recipes,render}.rs`
plus hooks in `world/{mining,redstone,redstone_io,ray_shapes,entities,spawn_eggs,combat}.rs`, `crafting.rs`; client `block_renderer(.rs|/special.rs)`.

- **Metadata**: floor button 5 (wide along x) / 6 (along z), ceiling 7 (x) / 0 (z): the lever's scheme, turned by `onPlaced` with the player like a lever.
  Box 6 x 4 px, 2 px high (1 pressed). Vanilla already powers the block below for metadata 5; 6 / 7 / 0 are added only with `bp_floor_buttons`.
  Every new branch tests the world's set first, so a world with the switch off treats a floor button like 1.6.4 does (no worlds hold one: vanilla cannot place them).
  Answer 12 ("they stay and keep working") is therefore met only while the switch is on; with it off an existing floor button follows 1.6.4's rule and may pop off.
- **Posts** (answer 14): tops of fence 85, nether fence 113, cobblestone wall 139, standing sign 63; never a side, never the wall sign. Levers need
  `bp_post_mounts`, buttons both `bp_floor_buttons` and `bp_post_mounts`.
- **Pane post**: server collision/ray box and client model (4 sides + top/bottom strip from the pane's top sprite; no CTM on the post). Half panes unchanged.
- **Carts** (answer 7): server only, in `player_interact_entity`: a minecart item in hand + a click on a cart whose cell (or the one below) is a rail puts a
  new cart on that rail instead of riding / opening the cart. Needs no client change or wire bit. Not on a rail: the click is the cart's as before.
  Cart-cart overlap is left to the existing cart collision.
- **Eggs on spawners** (answer 11): survival uses one egg, creative keeps it; type set, SpawnData / SpawnPotentials cleared, block entity resent via
  `notify_block_changed`. Eggs of mobs 1.6.4 cannot spawn (damage 0, giant ...) do nothing special.
- **Re-dye** (answer 1): colour = 15 - dye damage; exactly one cloth + one dye; same colour gives nothing (would waste the dye). Tried after the vanilla list.
  `DyeWool` got `MCRS|Ext` bit 18 so a client's menu (no world) predicts the result; it reads the process-wide `bp_ext::render` set.
- **`bp_ext::render`**: a process-wide mirror of the backports for code with no world (mesher, client crafting). Set only by the client from the
  announcement (never by the server code, so server tests cannot leak it); tests use `render::scoped`.
- Not done: screenshots (no local build allowed); the pane post / floor button look is unseen in game.
