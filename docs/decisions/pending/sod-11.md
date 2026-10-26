## D-pending: SOD-11 - cheap pipeline for fully-fogged sections: NOT built (measured first, below the 2 % gate)

**Gate (brief).** View 32 / Far fog, open landscape: if the GPU time beyond the fog end is < 2 % of the frame, stop.

**Measurement.** `tools/scripts/fog_bench.py --rounds 3 --views 32 --places surface,mountain`, 4K offscreen (the weak-iGPU stand-in), Vulkan build
(`cargo build --release -p client --features vulkan`; without the feature the client silently falls back to GL and `fog_cull` does nothing),
A = `MC_GFX_FOG_CULL=off`, B = `on` (LOWEND-FOG: sections wholly past the linear fog end are left out entirely = the upper bound of any
cheaper-draw scheme, since SOD-11 would still pay vertex work, rasterisation and depth/colour writes for them). Medians of 3 interleaved rounds.
- `surface` view 32: frame GPU 1.604 -> 1.522 ms (-5.1 %, of which the terrain pass 1.041 -> 0.999 = -0.042 ms = -2.6 % of the frame; the rest is
  noise in gui/other passes: other game clients ran on the PC, `waited N s` in the log).
- `mountain` view 32: 1.080 -> 1.097 ms (+1.6 %, terrain pass 0.685 -> 0.694): nothing to win.
- Earlier LOWEND-FOG numbers (`lowend-fog.md`, view 16): -3.5 % surface, -0.5 % mountain for `on`.
In the overworld the sections wholly beyond the fog end are only the corners of the square loaded area (fog end = view distance), and far sections
cover few pixels. The Nether and Short/Tiny already skip them exactly (`fog_cull=exact`, -42 % in the Nether).

**Decision.** The cheap pipeline can only save the texture/light fetch part of that <= 2.6 % (surface) / ~0 % (mountain), so it is below the gate:
not built, no setting `vk_fogged_section_pipeline`. Exactness would also need the sky-drawn rule (the cheap draw keeps depth, so the sky stays hidden
as in vanilla) plus a second pipeline per terrain pass (opaque/cutout/MSAA variants) for that gain.
**Open.** Re-measure on a real weak iGPU (fill-bound): if fog-covered fill is much larger there, SOD-11 can be revisited.
