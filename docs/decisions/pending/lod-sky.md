# LOD-SKY (audit finding 2, 2026-11-24)

- While the LOD is drawn (`lod_draw::fog_extent()` is Some) the sky pass, sun/moon, sunrise tint and shafts gate use `Options::sky_preset()` =
  `min(view_preset, preset_of(extent / 16))` (Far for any LOD reaching 256+ blocks); the fog colour's `4 - preset` and the fog brightness use
  `fog_preset_f()`, eased with `lod_draw::fog_ease` (1.5 s) so the colour does not jump. LOD off: `fog_extent` is None, ease 0: identical vanilla values.
- Choice: the sky pass itself (dome, sun, sunrise) switches on when the LOD comes in (no ease); only the colours ease.
- No new setting: part of the `lod` extension, as the audit says. No packet / format change, no COMPAT bump.
