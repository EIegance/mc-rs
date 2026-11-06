# SHINE slice 1 (emissive glow): decisions to confirm

Design: `docs/extensions/shine/PLAN.md`. Keys `shine_emissive` (off), `shine_glow` (100), `shine_tint` (off, file-only), `shine_bloom` (off, file-only).

- **Defaults.** The user decides whether (a) and (b) default ON; all are OFF in code for now (brief).
- **Not-yet-built rows are hidden, not greyed.** `shine_tint` and `shine_bloom` are `Shown::FileOnly` (in the file and the registry, on no screen), so the
  page never offers a switch that does nothing. Flip them to `Everywhere` when the slices land.
- **Glow Strength slider added.** Not in the brief: one slider (0-100 %, default 100) so the glow can be made subtle; it scales the mask in the shader and the
  XP orb / redstone particle light. 0 % equals off.
- **Which sprites glow** (my pick, `shine.rs` `rule_of`): lava, glowstone, fire, portal, lit lamp, redstone dust (whole sprite: the vertex colour carries the power,
  so an unpowered wire glows dimly, a powered one brightly), torch flames, redstone torch heads, powered repeaters / comparators / rails (their red studs),
  lit furnace fire, jack o'lantern face, end portal frame eye. Redstone ore shares one sprite lit and unlit in 1.6.4: it glows at 55 % either way.
- **Eyes need nothing**: spider, enderman and dragon eyes, blazes, magma cubes and fireballs are already full bright in 1.6.4. XP orbs (raised by 120 of 240 in
  vanilla) and redstone dust particles (vanilla: the cell's light) are raised to full by the glow.
- **GL renderer**: no per-texel path (fixed function); the terrain glow is Vulkan only, the XP orb / particle glow works on both. The hint says so.
- **Not done in slice 1**: dropped / held items and block-in-hand quads (emu path) do not read the mask; bloom and coloured light are plan only.
- **COMPAT**: not bumped (no block / item id, packet or world format changes).
