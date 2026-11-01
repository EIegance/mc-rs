## D-pending: SET-UI - the settings screen as six scrolling pages (not vanilla; `docs/extensions/settings-ui/PLAN.md`)

**What.** The in-game Extensions screen is one scrolling list per page with a tab row (Graphics, Performance, Gameplay, Interface, Backports, World),
a search box over all pages (label + description, every word must match), a yellow header per category and, per row, the vanilla-style control
(150 px, 110 px minimum) with its description wrapped beside it, always shown. Graphics / performance rows start the description with a coloured
cost tag. Defaults (left of Done) resets the current page; it is hidden while a search is shown. Options > Extensions opens the last page used;
Music & Sounds opens Interface at "Sound"; Video Settings' "Rust Graphics..." opens Graphics. Old page names still open (`--open ext:video`).

**Registry.** `Setting` gains `ui: UiPage`, `category`, `cost: Option<Cost>` (builders `.at(U::Page, "Category")`, `.cost(C::..)`); categories are
listed per page in `UiPage::categories()` (that is the order of the headers). `PageId` and `PAGES` stay: they are the launcher's and the Server
Manager's grouping (the 12-controls limit still applies there, and only there). The dedicated server's keys are on `UiPage::Server` (no game page).

**Decisions that the plan did not settle (nearest to the plan):**
- Backports rows are on the in-game Backports page now (they were launcher-only); they read and write the settings store like the other
  store-backed keys. The status line "Applies to the next world" does not name store-backed keys (no start snapshot kept for them).
- Option Hints stays as a row (Interface > Screens): the descriptions are always shown, but the sorting screens, container buttons and the vanilla
  Video Settings hover text still honour it. The row's hint says so.
- Pages: low-end and particle rows moved to Performance (Resolution, Particles, Low-End); Frame Rate, culling, Vulkan optimisations and render
  paths are Performance categories. Light overlay, zoom/orbit camera, sorting, sound and HUD are Interface. World holds world generation, the
  rules (bedrock, trapdoors, content packs) and the integrated server's distances. Gameplay holds controls, enchanting, mobs, statistics, skin sharing.
- Cost tags (what turning the row up costs a weak iGPU, or what it saves): High: Render Dist. and Uncapped FPS; Medium: Entity Distance and
  Anti-Aliasing (FXAA/SMAA low, MSAA high, `f2-f3-aa.md`); Low: mipmaps, anisotropic, biome blend, dynamic lights (`gfxfix-3`: no remesh), far clouds
  (+0.04 ms GPU, `clouds-far.md`), chunk fade, upscaler sharpening, flight recorder; Saves time: render scale (frame -39 % at 50 %, `lowend-2`), fast rain
  (iGPU ~9 -> ~4.5 ms, `lowend-5`), cull leaves, fog culling (-42 %, `lowend-fog`), all culling and Vulkan/OpenGL optimisation switches, Performance
  Layer, Background FPS, particle amounts. Most rows have no measurement of their own: the tag is from what the row does. Frame limiter, render paths and the
  Vulkan tier carry no tag or "No cost".
- Layout: tabs use the short form ("Perf.", "Interf.", "Backp.") when the title does not fit; the list keys are Up/Down/PageUp/PageDown/Home/End and
  the wheel; Left/Right/Tab change the page while the search box is not focused; typing a letter starts a search; Escape clears the search, then closes.
- Launcher and Server Manager are unchanged (they follow `PageId`); their Extensions tab can adopt the big pages later.

**Not verified here.** No screenshot (no local build allowed); the layout maths is tested with a 6 px glyph, wider than the real font.
