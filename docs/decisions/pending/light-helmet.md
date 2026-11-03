# LIGHT-HELMET (Illumination helmet enchantment + light cone)

Setting `illumination_enchant` (Gameplay > Enchanting, default ON, NextWorld; server.properties `illumination-enchant`, default true). Off = byte-identical to before.

Decisions made (the spec did not settle them):

1. **Id 8.** 1.6.4 uses 0-7, 16-21, 32-35, 48-51; the backports 61, 62 (Luck of the Sea, Lure). Name "Illumination", key `enchantment.illumination`.
2. **Table numbers = Respiration's**: weight 2, `min = 10 * level`, `max = min + 30`, levels 1-3, helmet-only (`ArmorHead`), compatible with every other helmet enchant.
3. **Enchanting rework**: it needs no config rows. Like Luck of the Sea / Lure the rework "knows nothing of" the enchantment: it is picked with its weight 2, has no quality value and no above-vanilla bonus, `power.weight` does not apply. (Adding rows would change the key count of `enchanting-rework.properties`; say if you want `weight.illumination` etc.)
4. **Process switch**, not a packet: `mc_core::illum::set_active` (server start / integrated world open). No packet changes (the helmet's NBT already reaches the watchers through the equipment packet), so `mc_update::COMPAT` stays 9. An old client shows no name line and no cone.
5. **Cone**: eye, along the look vector (own player: camera in first person; third person: the body's eye and look; others: head yaw/pitch, interpolated). Level `15 * (1 - (d/reach)^2)` times `smoothstep(cos 32 deg, cos 11 deg, cos angle)`: full inside 11 deg, none from 32 deg, none behind. Reach I 12, II 20, III 28 blocks. Quadratic falloff so the beam holds its brightness and ends at the reach (a linear `level - d` is dim by half the reach on the lightmap's 0.8^n curve).
6. **Glow**: the same source also glows as a point light of level `4 + enchant level` (5/6/7) round the wearer.
7. **Budget**: a cone is one source (one of the 8 / 32; with `dynamic_lights` off at most 8 cones). One uniform vec4 per light more (`dyn_cones`, +512 bytes, block still 1920 of the 2048 stride); per vertex only the lights of the section's mask pay a dot product and a smoothstep.
8. **`dynamic_lights` off**: cones are still gathered when `illumination_enchant` is on and the native Vulkan terrain draws. The dynamic lights' strength slider does not scale cones.
9. **No occlusion**: like the point lights the cone passes walls (a per-vertex ray test is not cheap); a thin wall lights the far side. A cheap fix did not exist.
10. Cones use interpolated positions in `fast` mode too (a turning head would stutter at 20 Hz).
11. Creative inventory: Illumination books I-III join the Tools / search tabs while the process switch is on (so not on a remote server whose switch the client does not know).
12. `/enchant` (server commands) accepts Illumination while the switch is on.

Screenshots: not taken (the PC build was not used; see the report).
