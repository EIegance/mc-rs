## D-pending: In-game Rust graphics settings and the fog curve editor (VK-UI)

**What.** Video Settings (user decision 2026-10-19): no buttons for 3D Anaglyph and Advanced OpenGL (options keep their values), Use VSync moved to the Anaglyph place,
a frame rate slider (`fps_limit`) where Advanced OpenGL was, "Rust Graphics..." bottom right, Done vanilla, and a render distance slider replaces the Far / Tiny button
(OpenGL 2..16, Vulkan 2..32; options.txt gets the nearest preset, rust-graphics.txt the exact number: `render_distance` with Vulkan, the new `render_distance_gl` with
OpenGL, removed for 16 / 8 / 4 / 2 so a preset runs exactly as vanilla; OpenGL custom numbers use VK-RD's window / fog code, the launcher gained the key). The Performance
button stays: the slider overrides it while `fps_limit` is set (left end = no key = Performance decides), pressing Performance clears the key. Behind "Rust Graphics..."
(`gfx_screens.rs`): a hub with Renderer (renderer, vk_tier, terrain / particle / entity paths, gpu_culling), Performance (particle culling, Max FPS, frame limiter, limiter
point; Particle Amounts below it), Details (VK-D toggles, fog scale, fishing-line fix), Lighting (client relight) and Fog (mode, start, "Edit Fog Curve..."); the old Render Distance
sub-screen is gone (the slider is on Video Settings). `fog_curve_screen.rs` is the editor (graph with grid and axis labels, click adds a point, drag moves, right-click removes,
end points stay and move up / down only, Reset / Mode / Done, read-out of the hovered point, no dimming so the world behind shows the fog). Operations are in `fog_curve_edit.rs`
(thousandths, a gap of 0.01, at most 16 points, ends pinned at x = 0 and 1). Buttons are data (`gfx_rows.rs`); hover text is a vanilla-style tooltip.

**Persistence.** The file is the truth: `gfx_options::Store` keeps the file's key=value map (unknown keys survive), edits patch it, `save_if_dirty` writes it when a screen
closes, when the game saves its options, and at exit. The game's file starts with `# written by the game`; the launcher (`Layout::adopt_game_graphics`) takes the values of
such a file over when it starts / every half second while open / before each launch, and writes its own header back, so a launcher edit after that is not undone. The old
VK-RD gap (the slider was session-only) is closed: `set_render_distance` writes the key. Edits win over an `MC_GFX_<KEY>` variable of the same key (tests set options that way).
Applied at once: booleans, details, particle amounts, fps_limit, render distance, fog mode / start / curve (also to the Vulkan shaders). After a restart (said in the hover text and
a yellow line): renderer, vk_tier, the three paths, gpu_culling, client_relight, frame_limiter, limiter_point. The launcher gained terrain / particle / entity path fields.

**GL.** Vulkan-only rows and the curve editor button are greyed with a red note (hover and a line at the bottom); the editor itself says OpenGL draws vanilla fog.

**Alternatives.** The button next to Done (first build; the user chose the layout above, `docs/reports/vk-choices/vk-ui.md`). GL render distance as the Vulkan key (rejected: the launcher writes 12 always, which would change every GL run). A slab-shading row under
Lighting: not added, the key does not exist yet. The editor with free end points: rejected, "end points stay". Writing every key from the options (not the map): rejected,
it would leak `MC_GFX_*` values into the file and drop keys a newer launcher writes.

**Evidence.** Client + launcher tests on GCP (rows, store, file round trip against `crates/client/testdata/rust-graphics-sample.txt` that both crates pin, curve editing);
17 GUI / ench / sign / book / skull / pack / toast scenes at 0.000 %; pictures `docs/reports/vk-choices/vk-ui/` (`tools/scripts/vk_ui_shots.py`); live check
`tools/scripts/check_vk_ui_live.py` (Vulkan client, clicks through the screens with `MC_MENU_DO`, restarts, reads the file: LIVE CHECK OK).

**Not ported / open.** Frame limiter kind and point apply at the next start (the loop reads them once). No translations (English only, like the other Rust extensions).
