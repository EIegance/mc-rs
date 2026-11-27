# render-fix-acf: PKG-A, PKG-C, PKG-F of render-robust-audit-1127 (render-vk only, no look change)

- F2: a failed `create_swapchain` with a non-null `oldSwapchain` destroys the old swapchain + images and starts the retry from null
  (`old_after_create_failure`).
- F3: `SurfaceLoss` never gives up; backoff 250 ms -> 2 s (doubling), one log line per minute. `SURFACE_GIVE_UP` is gone, so the
  30 s test was replaced (`a_lost_surface_is_retried_with_backoff_and_never_given_up`). Frames are skipped meanwhile (ticks go on).
- F8c: `SuboptimalGate`: after 3 suboptimal-driven rebuilds with identical surface caps (extent, transform) SUBOPTIMAL is ignored
  until resize / present-mode change / OUT_OF_DATE. Applies to acquire and present.
- F4 (decision): `usable_devices` tiers: graphics + baseline (`Caps::missing()` empty, so it also needs D32 / B8G8R8A8) + not CPU;
  else graphics + baseline (software device); else graphics only (old behaviour, so a lavapipe-only machine / test VM still runs
  Vulkan and the error still names what is missing). `MC_VK_DEVICE` sees all graphics devices. Costs one extra `Caps::probe` per device
  at start.
- F7: `Ring::trim` drops chunks after the first idle for 600 resets of their slot (about 30 s at 60 fps, 3 slots); vertex, staging,
  uniform, instance rings only (indirect / pose stay: small). Buffers and the keyed descriptor sets are retired through the graveyard
  and leave `ubo_sets` / `inst_sets` at once. A huge first chunk is never trimmed (spec: keep the first chunk).
- F8a: particle texture one-shot submit waits `FENCE_TIMEOUT_NS` (10 s). F8b: `pipeline_cache::save` prunes this card's files of
  other driver versions.
- No COMPAT bump (no packet / format change). No setting (robustness fixes, no behaviour change when nothing fails).
