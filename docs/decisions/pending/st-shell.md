# ST-SHELL decisions (World Studio production-app shell)

- Docking: no egui_dock dependency (a version for egui 0.36 was not confirmed, and the panel set is fixed). The shell uses egui side
  panels (resizable by dragging) with an own `dock.rs` that remembers sizes, bottom tab, workspaces and their text form.
  Panels cannot be torn off or floated yet; tab dragging between panels is not there.
- Layout: tools strip + document tree (left), inspector (right, the old pages and placeholders), viewport (centre, the unchanged
  seed map / 3D / side / builder / structures viewers), bottom panel tabs Problems / History / Server (live), status bar.
  The undo history is a bottom tab now (Ctrl+H), no floating window.
- Tools strip = the five viewport tabs (M, V, X, B, T) plus Find / History / Hide. The plan's Probe / Sculpt / Stamp / Region /
  Measure / Section tools belong to the viewport slices (Vulkan viewport, ST-VK) and are not faked here.
- Shortcuts changed: Tab hides all panels (was: next viewport, now Ctrl+Tab); Ctrl+P hides the inspector; Ctrl+N start screen;
  Ctrl+Alt+1..4 workspaces. F5 regenerate, Ctrl+J / G / E layer commands, [ ] brush size wait for the layers editor / tools.
- "Advanced" fold per inspector: the schema has no advanced flag, so every row stays visible (Changed only / Ctrl+F filter exist).
- Menu "World" was renamed "Generate" (user's list: File, Edit, View, Generate, Help); workspaces and panels sit under View.
- Start screen shows on a hand start only (any MC_STUDIO_* variable or MC_NO_FOCUS skips it; MC_STUDIO_START=1 forces it).
  Preset thumbnails are drawn from the preset id (a stand-in; real generator thumbnails come with the preset gallery work).
- Recent files and saved workspaces live in the eframe session storage (keys `studio-recent`, `studio-dock`).
- Preview detail (View > Preview detail: Terrain shape, Surface, Caves, Ores, Trees & foliage, Structures, Population; presets Terrain only,
  Terrain + caves, Full): the flags are stored with the workspace layout (`Layout.detail`, `Detail` in dock.rs) and shown in the status
  bar. The preview generator (map_ui / gen3d / mesh) has no per-pass switches yet, so nothing is passed on: slice 14 (ST-REGEN)
  reads `app.shell.dock.layout.detail` and skips the passes. Exports and real worlds always generate everything.
- The light theme stays as a View option (restyled flat); the launcher's Minecraft textures are no longer used by the Studio.
