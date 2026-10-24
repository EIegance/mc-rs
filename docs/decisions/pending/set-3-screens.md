## D-pending: SET-3 - the in-game Extensions screens are generic, built from the `mc-settings` registry (hub of category buttons)

What: Options > Extensions... opens the hub (Alternative A of SET-ORG): a 2-column grid of category buttons (Video, Performance, Low-End, Music & Sounds,
Quality of Life, Gameplay, Advanced) in vanilla's style; each opens a page of option buttons, a page's "..." buttons open its sub-pages, Done goes up one level.
One screen class (`settings_screens.rs`, `SettingsScreen`) draws every page; `settings_model.rs` (no drawing, no game state) decides what a button shows and does.
A new option is one registry row; no screen code. Music & Sounds is also the button of Options (5b.2) and opens the same page (`PageId::Sounds`).

Rules as built:
- **Layout**: rows in registry order, then the "..." sub-pages, vanilla's grid (150 px buttons, 160 x 24 px), Defaults left of Done on a page (Done alone on the hub; a
  page of nothing but "..." buttons, Advanced without Vulkan, has no Defaults). Status lines (centred, 10 px) end 4 px above the bottom row; a page of 12 buttons leaves room for 3.
- **Defaults**: asks "Reset <page> to the defaults?" (vanilla's `ConfirmScreen`, Yes / Cancel), then sets the page's own rows (both keys of a Render Dist. / Graph Culling
  pair) back to their defaults for the running renderer and build; sub-pages keep their values. Keys with a Game Setting notch (Max FPS, Render Dist.) are removed.
- **Renderer rows**: a row of the Vulkan renderer is greyed while OpenGL runs and hidden in a build without Vulkan (a page whose rows are all hidden loses its button, the
  Vulkan sub-page); status line `Needs the Vulkan renderer.`. The Renderer choice itself is greyed in a build without Vulkan (no status line). A row whose `needs` toggle is off is greyed.
  The button of a pair (Render Dist., Graph Culling) shows and edits the running renderer's key.
- **Controls**: Toggle (ON/OFF), Choice (cycles), Slider with the notches `[low] min..max [high]` (Game Setting / Off / Unlimited; Fog Scale shows per cent, the file the
  factor), the fog curve editor's button (opens `FogCurveScreen`, kept). No `KeyBinding` control exists in the registry (5b.3: the zoom key stays in Controls), so nothing to draw.
  Live apply as before: extension keys through `ext_options::edit` (written at once), graphics keys through `gfx_options::edit_many` (written when the options are saved).
- **Option Hints** (`option_hints`, off): gates every tooltip (the registry's one sentence); navigation buttons have none. Status lines stay always, per page and
  only for that page's rows: `Restart to apply: X` (keys changed since start that need a restart), `Applies to the next world: X`.
- **Render Dist. row** = the vanilla slider's edit (`set_render_distance` + `viewDistance` of options.txt to the nearest preset, saved when the slider is let go).
  Known quirk: with OpenGL a preset distance (2 / 4 / 8 / 16) removes `render_distance_gl` (vanilla's preset decides, as before), so the Extensions slider then reads
  "Game Setting" at that notch; the exact numbers 3, 5-7, 9-15 read back as themselves. The Video Settings slider (5b.2) shows the number either way.

Removed (replaced by the hub): `ext_screens.rs`, `gfx_screens.rs` (the Rust Graphics hub and its Renderer / Performance / Terrain / Particles / Details / Lighting / Textures / Fog /
Light Overlay / Zoom / Music & Sounds screens), `gfx_rows.rs`, `ext_rows.rs`; Video Settings' "Rust Graphics..." button and its `screen:rust` script step (the slot stays
empty until SET-4); `--open rustgfx:*` and the scene key `rustgfx=` (now `--open ext[:<page>]` and `optgui=ext:<page>:x:y`, pages by title: video, fog, details, performance,
frame rate, vulkan, low-end, particles, sounds, qol, zoom, light overlay, gameplay, advanced, flight, and `curve`). The Max FPS slider on Video Settings now reads the registry row.
The tooltip helpers moved to `settings_screens.rs`. `settings_registry_tests` lost its comparison with the deleted row tables (the registry is the only table now).

Scenes: Rust-only `xui_ext_{hub,video,performance,vulkan,sounds,hints,curve}` replace `vkui_{hub,renderer,performance,details,lighting,particles,textures,fog,curve}`,
`xui_ext_{gameplay,graphics,world,flight}` and `xui_sounds`; `vkui_video*` now open Video Settings with `optgui=`. `vk_ui_shots.py`, `live_gfx_check.py` (GUI path scene) and
`check_vk_ui_live.py` (hub steps) follow.

Alternatives: Alternative B (tab column; rejected by the user); a per-page hand-written screen with the registry only for labels (what the old screens were: 2000+ lines that drifted
from the launcher); resetting a page by writing every default word (rejected: removing the key gives the same value and keeps the file free of defaults).

Evidence: `settings_model::tests` (tree = registry in the three renderer / build cases: every page reachable from the hub, at most 12 buttons, every button exactly once;
Defaults resets only its page for every page and case; greyed / hidden / status line; hints gate; every notch of every slider reads back; pair keys; page names) and
`settings_screens::tests` (layout at 320, 427 and 341 px width, ids, snapshot words accepted by the registry).
