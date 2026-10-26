## D-pending: PT9 client batch (user playtest 2026-10-26)

**PT9-FADE (chunk fade-in)**
- True opacity 0 -> 100 %, no colour shift. Chosen: **dithered coverage**, not blending. Blending the opaque/cut-out layers needs the fading sections drawn
  after the rest, back to front (the arena draws them in any order, GPU-culled), and shows a section's own far faces through its near ones. Dither is order
  independent: an 8x8 Bayer threshold per pixel, `discard` where `fade <= threshold`, so what is behind shows (the clear colour, sky, other terrain).
  With MSAA the sample mask keeps the fade's share of the samples (stratified thresholds), which is smooth. The water layer (already blended) multiplies its
  alpha by the fade. Cost: without MSAA the pattern is visible as fine grain while a section fades (0.6 s default). If the user dislikes the grain, the next
  step is a separate blended pass for the fading sections only.
- The solid-quad pass got its own fragment entry point while the fade is on (`fs_solid_fade`) so the discard never costs the pass without the fade its early-Z.
- Slide-up and `chunk_fade_slide` removed everywhere (registry, code, tests, sample file, the `fade_mid_slide` scene, docs). Fade off is byte-identical
  (`fade_off` == `fade_done` pixels).

**PT9-PAGES**: Video > Fog and Video > Sky & Clouds are one page, "Fog, Sky & Clouds" (`PageId::FogSkyClouds`, 12 controls: 5 fog rows incl. the curve editor
button, then the 7 sky/cloud rows). Keys and defaults unchanged; the launcher/server manager follow the registry. `--open ext:fog|sky|clouds|skyclouds` open it.

**PT9-DYNLIGHT**: `dynamic_lights_strength` 0-100 % (step 5, default 50, Live), Video > Details under Dynamic Lights. Not greyed with the lights off (the
`needs` link only knows toggles). Strength = the light's BRIGHTNESS share: the light level of every source is lowered by `ln(s) / ln(1.25)` (the lightmap
falls 0.8 per level; 50 % = 3.1 levels), so the light is dimmer and also reaches less far; 0 % = no light; 100 % is untouched (same sources, same bits).
A plain level scale (14 -> 7 at 50 %) was tried and was far too dark. It applies to the terrain and the CPU hooks (models, hand) alike because it scales the
sources. The default changed from "100 % look" to 50 %, as asked; `MC_GFX_DYNAMIC_LIGHTS_STRENGTH=100` gives the old look.

**PT9-NATIVE**: `non_native_rendering` (off, Live, Low-End page above Render Scale). Off: `render_scale::get()` says 100 and `upscaler()` says bilinear whatever
the options hold, so `render_scale::active()` and `taau_active()` are false and the frame loop records no world target, no stretch, no TAAU/FSR/sharpen pass
(only the Anti-Aliasing option can still open the bracket, as before). Render Scale, Upscaler, Sharpness and TAAU Sharpness are greyed while it is off.
- Migration: a settings file with no switch and a `render_scale` under 100 or `upscaler=taau` gets `non_native_rendering=on` when read (`parse_file`, so the game and
  the launcher agree). Because defaults are not written, an explicit `off` is kept in the file while such a scale is in it (otherwise the next read would turn it on again).
- Chosen: only a scale under 100 or TAAU counts as "non-native" (nearest/sharp/fsr at 100 % did nothing before either, except with AA on).
- `--render-scale <100`, `--upscaler taau` and the `MC_RENDER_SCALE` / `MC_UPSCALER` variables (scenes, bench scripts) still switch it on unless
  `MC_NON_NATIVE_RENDERING` says otherwise.
