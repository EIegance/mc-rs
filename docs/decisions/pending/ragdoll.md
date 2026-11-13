# RAGDOLL RD-1 decisions (agent-ragdoll, 2026-11-11)

Spec: `docs/extensions/ragdoll/PLAN.md`. RD-1 = CPU physics + collapsing the own player locally (no relay, no packets, no COMPAT bump).

- **D7 get-up triggers: (a)** the key again or any movement / jump key (forward, back, left, right, jump). A movement key that was held when
  you collapsed does not count until it was released once (you run, press the key, keep running: you stay limp). Sneak does not get you up.
- **D8 hits: (a)** a hit moves the player entity by the normal knock-back; the body gets the entity's horizontal velocity jump as an
  impulse (`Body::kick`), so a hit throws a limp player around. Nothing new server-side.
- **D3 key default:** unbound (code 0, "None" in Controls, Escape unbinds). Listed as the last Controls row; with Inventory Sorting off the
  two sort rows are hidden and the ragdoll row takes their place (`ControlsScreen::key_at`). Hidden and inactive in the parity menus.
- **Camera:** RD-1 uses the F5 view behind the player (perspective 1; the previous one comes back at the get-up), not the orbit-camera
  machinery: the mouse turns the player's facing, which swings the camera round the body; no wheel zoom, and the camera looks at the eyes of
  the standing entity, not at the torso. A torso-targeting orbit view is left for RD-3 (needs `orbit.rs` changes).
- **Get-up:** the ragdoll's frames are frozen for the 6-tick blend (no physics during it); the camera returns at the start of the blend.
- **Anchor:** a zone, not a spring to the box centre: the torso is free within 0.9 blocks of the entity's feet column and 0.5 below / 1.5 above
  the feet, outside it is pulled back (stiffness 0.1 per iteration). A body lying flat at the feet would otherwise be dragged up to the
  entity's box centre.
- **Particles:** 8 corners plus edge mid-points on edges longer than 8 pixels (68 in all) so a limb does not pass through a block corner
  between its corners. Friction is 0.6 everywhere (ice 0.02 is RD-3 with the water / lava work).
- **Cape:** not drawn while limp (RD-3 draws it in the body frame). Armor, held item, helmet block follow through the model's parts.
- **Entity ids:** bodies and the published frames are keyed by the world entity id (`EntityBase.id`, u64), not the network id; RD-2's remote
  bodies map the network id to it.
- **Seed:** the collapse seed (spin / lean direction) is a mix of the game tick and the player's x; RD-2 replaces it by the relay seed.
