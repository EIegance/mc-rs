# SET-VK: the Optimisations pages (same picture, faster)

Status: built on branch `worktree-agent-a4ffdaad35e9ddecb`; coordinator to confirm the tree.

## What moved

- **Performance > Optimisations** (new, under Performance; 8 buttons): No-Error Context (OpenGL), Occlusion Culling,
  Particle Culling, Lazy Animation, Region Culling, Entity Graph Culling, Draw Lists (was Frame Rate), Graph Culling
  (Vulkan and OpenGL share one button, as before).
- **Performance > Vulkan Optimisations** (new, under Performance beside Vulkan; 12 buttons): GPU Culling, GPU Translucent,
  Near-to-Far Terrain, Early-Z Terrain, Compact Vertices, Indirect Entities, Emulator Thread, Native Model Walk,
  Cheap Hidden Entities, Cached Clouds, Sky After Terrain, Early Alpha (was Low-End).
- Vulkan keeps Vulkan Tier only; Low-End loses Early Alpha and keeps its real low-end rows.
- Not under Vulkan: the launcher's page list only goes one level below the hub, so a page under Vulkan would not be listed.

## Why two pages, not one

Twenty-one rows do not fit one page (MAX_CONTROLS = 12), so the Vulkan-only rows go to a page of their own under Vulkan.
Renderer-neutral and OpenGL rows stay on the Performance one. Keys, defaults, apply modes, renderer gating and hints are unchanged.

## Kept on Performance (not lossless)

- Performance Layer and Chunk Fill: `fill_order` needs `perf_layer`, so they stay on the same page.
- Fog Culling `On` is not lossless (sky shows), so Fog Culling stays on Low-End.

## Decisions taken

- Titles: "Optimisations" (under Performance) and "Vulkan Optimisations" (under Vulkan). The nav text must start with the title.
- SETTINGS keeps page-contiguous order (the file's `# [Page]` comments follow it); `rust-*-sample.txt` keys are unchanged, so no sample file changed.
- Scene `xui_ext_performance.txt` (Frame Rate... and Vulkan... buttons) still exists; the Performance page keeps those buttons.
