## D-pending: P7-12 entity / player lighting: not reproduced, three oracle scenes added

**What.** Playtest 7 screenshots 7-9 (third-person player on grass beside water, daylight) were reported as "entity lighting off". Checked against the
original client; nothing in the port differs, so no code change. Added scenes (golden = the original client, Rust diff 0.000 %, Vulkan native and
emulated entity paths 0.000 % too via n1_look.py): `p712_east` (F5 behind the player beside the pond, daylight, players / mobs facing +x, -x, +z, -z,
armour, sneak), `p712_dusk` (same line-up, time 12100), `p712_shade` (new synthetic world `ents_shade`: a stone roof, entities at different depths
under it and in the open). Existing `ents_players`, `ents_night`, `view_*` scenes stay at 0 diff.

**Why it looks "off" (vanilla).** `RenderHelper.enableStandardItemLighting` sets its two lights in WORLD space (the camera rotation is already on
the modelview): top faces get 0.4 + 2 * 0.6 * 0.81 = clamped 1.0, faces looking along +-z 0.4 + 0.6 * 0.57 = 0.74, faces looking along +-x 0.4 + 0.6 * 0.16
= 0.50. So the same model is 1.5x darker when it faces east / west than when it faces north / south, and its head top is fully bright. Measured in
screenshot 7: shirt / pants / arm are 0.64-0.69 of the same texels in our (oracle-identical) north-facing scene = 0.50 / 0.74 = 0.68. The light cell
(`floor(y - yOffset + 0.66 * height)`, local player yOffset 1.62, remote players 0) and the lightmap coordinate are the oracle's (scenes above).
The tan / cream head in the screenshots is the profile skin's hat layer (default Steve's hat layer is fully transparent: (0,0,0,0)), not lighting.

**Alternatives.** Changing the light directions or clamping to look "nicer": rejected (vanilla, hard rule 1).

**Evidence.** `screens.py all p712_east p712_dusk p712_shade`: 3/3 at 0.000 %; `n1_look.py` on the same scenes plus ents_players / ents_night: 0.000 %.

**Left / not covered.** Natural-terrain scenes cannot hold `player` entities (scene_entities `new_server_player` reads the surface height at the world spawn
chunk, which the saved scene world need not contain: panic "chunk 13,14 not loaded"); stale server light (P7-14) is a separate matter.
