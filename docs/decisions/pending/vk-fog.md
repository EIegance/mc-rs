## D-pending: Fog presets and a custom fog curve (VK-FOG; not vanilla, an extension)

**What.** Options-file block (`fog_options.rs`, parsed by `gfx_options::resolve`): `fog_mode=vanilla|preset|curve` (default `vanilla`),
`fog_start=off|0.8|0.6|0.4|0.2` (default `0.8`, used by `preset`), `fog_curve=x:y,x:y,...` (default `0.25:0,1:1` = vanilla's linear fog, used by
`curve`; 2 to 16 points, x strictly increasing, x and y in 0..1, piecewise linear, flat before the first and after the last point). Launcher: a
"Fog" group (mode, start, curve text with a check). `FogCurve` (parse, `amount`, `Display`) is what the later VK-UI curve editor uses.

**Vanilla's cases** (`GameRenderer.setupFog`, `game.rs`): blindness (linear 0.25 x..x, x = 5), water (exp 0.1), lava (exp 2.0), the render-distance
fog (linear `0.25 x far .. far`, mode -1 for the sky `0 .. 0.8 x far`, far = `256 >> view` shortened for darkness), the Nether / End "thick" fog
(`0.05 x far .. 0.5 x min(far,192)`). OptiFine's Fog Start sets the start as a fraction of the end (start = fraction x end), so the presets replace
only the render-distance fog's start (end stays `far`, the darkness shortening and `fog_scale` still apply). Mode -1, liquids, blindness and the
thick fog stay the game's (an OptiFine "off" in the Nether would change its look; the user asked for the overworld distance fog). `off` = linear over
`1e8 .. 2e8` for GL (factor 1 everywhere) and `FogKind::Off` for the Vulkan native passes. The clouds use mode 0 and so follow the preset / curve.

**GL vs Vulkan.** Presets are plain linear fog start / end: both renderers, exactly. The curve needs a shader: Vulkan only; the GL renderer draws
`curve` as `vanilla` (`vk_backend::fog_curve_active`; the launcher hover text says so).

**Vulkan implementation.** Curve mode = linear fog with x = distance / `end`, factor `1 - amount(x)`; the 16 points ride in each fogged shader's
uniform block (no extra descriptor): terrain `Pass` (+128 bytes, stride 256 -> 512), particles `Frame` (+128, stride 1280 -> 1536), emulator `Ub`
(+128 = 720 bytes, written only in curve mode). The emulator (uber shader: GUI-less world passes, entities, sky, clouds, hand) takes a private
`glFogi(GL_FOG_MODE, 0x7F10)` the client sets only while Vulkan runs, plus `FLAG_FOG_CURVE` (bit 25) in its flag word; terrain / particles use
`FogMode::Curve` (code 4). The curve itself is `render_vk::fog_curve::set` (once, at init). The shader loop (15 segments, the last point repeated as
padding) is `Curve::amount` line by line. Not a texture: 16 points are exact, a sampled table would blur corners. Cost: 15 compare-and-lerp steps
per fragment in curve mode only; the other modes are unchanged (default frames identical).

**Alternatives.** A 64..256-sample 1D LUT (texture or uniform array): more descriptors or a bigger block per draw, and inexact at corners. A single
new `Fog` field in every struct literal (tests): a `FogMode` variant touches fewer lines. Applying the preset to the Nether's thick fog: not done.

**Evidence.** See the commit and `docs/reports/vk-choices/fog.md` (pictures, numbers). Tests: `fog_curve` (evaluation, packing), `fog_options` (parser,
presets), launcher (file keys), GPU tests (terrain, particles, emulator) that compare the pixel with the CPU twin under validation.
