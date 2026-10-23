## D-pending: EXT-SKINA - semi-transparent skin pixels blend (extension `skin_transparency`, off by default)

**What.** Rust-only option `skin_transparency` (`--skin-transparency on|off`, `MC_SKIN_TRANSPARENCY`, key `skin_transparency` of
`rust-extensions.txt`, Options > Extensions > Graphics "Skin Transparency" (applies live), launcher Extensions > Graphics). Off (default) is
vanilla's draw, call for call (all scenes unchanged). On: a player's model is drawn in two halves (`skin_alpha.rs`, `entity_render.rs`):
the opaque half in the batch's normal pass (alpha test `GREATER 0.998`: only alpha 255), the blended half after every entity of the batch
(`render_translucent_skins`, farthest player first): `BLEND SRC_ALPHA/ONE_MINUS_SRC_ALPHA`, depth test on, depth writes off, alpha test
`LESS 0.998` (alpha 0..254). The first-person arm does both halves back to back. Plain GL state calls, so both renderers
(GL, Vulkan emulator, native entity path) share the code.

**Skin alpha today (option off) vs vanilla 1.6.4.** The port never runs `SkinImageProcessor` (vanilla: `setOpaque` on head (0,0,32,16)
and the lower half (0,16,64,32), `setTransparent` clears the hat area (32,0,64,32) when it has no texel under alpha 128): the skin file
is used as it is. The entity pass has alpha test `GREATER 0.1`, blending off: alpha 0..25 is not drawn, 26..255 is drawn opaque. So a
deleted pixel is a hole on the base layers too (vanilla would force them opaque) - "it's perfect" (user), kept. With the option on alpha 0
stays invisible (blend factor 0, no depth write: identical pixels) and alpha 255 stays exactly as it is.

**Decision: both layers.** The base layers are not forced opaque (the port never did) and semi-transparent pixels show on the base layers
and on the hat layer alike (the user's intent). Alpha 1..25 (dropped by the 0.1 alpha test today) blend too, at 0.4..10 % opacity.
The hat is the model's last part, so it blends over the head; the body behind shows because the opaque half wrote the depth and the
blended half does not.

**Draw order.** The blended halves come after all entities of the batch (and after the pickup particles), so a blended pixel is composited
over every opaque one whatever the order of `World.entities`; P7-12's order is untouched (the opaque halves are drawn in place, the
deferred ones keep a clone of the `PlayerEntity`). Two blended players are sorted far to near. Not split (drawn as before): a spawner's or
GUI's player (`at` given), an invisible player, an occlusion-hidden (dry) one. The deferred pass starts with `Lighting.turnOn()`, so the
blended texels of a player never take the flipped lights a stuck-arrow player left earlier in the batch (vanilla's leak stays on the
opaque half only).

**Alternatives.** One pass with blending on and depth writes on (hides the body and the entities behind a blended pixel); one pass
in place, depth writes off (a farther entity drawn later overwrites a blended pixel: needs the deferral); a shader/discard approach (the
GL fixed function has none); forcing the base layers opaque like vanilla (not the user's intent).

**Evidence.** `tools/scripts/check_skina.py` (test skins generated at run time, nothing committed; pictures in `.gib/skina/`): steve and
a holes-only skin (alpha 0 / 255): option off == on byte for byte, GL and Vulkan, players and first-person arm; the semi-transparent skin
differs only on the model, GL vs Vulkan agree (0.02 % at tolerance 2, the same as without the option). Existing player / hand scenes
(104) at 0.000 % with the option off and on.

**Left.** Skull blocks / player heads and armor layers are not part of it; a skin without the option's pixels looks the same on and off.
