# RENDER-FIX-E: VRAM budget (PKG-E, audit F5)

- `VK_EXT_memory_budget` is enabled when the device lists it (optional; `Caps.memory.budget_ext`). Without it nothing changes (no cap, no F3 line).
- `Device::memory_budget()` sums usage / budget over the device-local heaps, cached 1 s; `invalidate_memory_budget()` after an LOD arena is made so a burst of
  arenas in one second sees fresh numbers.
- LOD: a new device-local quad arena is refused when `used + arena > 90 %` of the budget (`lod_may_grow`; one log line). Existing arenas stay; host/sysmem
  arena modes are not capped. The terrain arenas are not capped (the audit names LOD only).
- Decision: the refusal also applies to the first arena of a layer (LOD then shows nothing in that layer until memory frees up); `used` is the whole process.
- F3: modern F3 right column, line `VRAM: used/budget MB (n%)` after the GPU lines (Vulkan only). The classic F3 stays vanilla. No setting (no look change
  when there is room; the audit gives none). No COMPAT bump (no packet/block/format change).
