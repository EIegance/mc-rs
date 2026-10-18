# Client performance and graphics track (Vulkan core)

Requirements from the user, 2026-10-18. **Priority (user): this is the FIRST extension we build**, ahead of the mod
system (item 3, M1...) and the other extensions; it ranks right after playtest fixes in `docs/QUEUE.md`. This file is the source of truth for every agent on this track: read it whole
(it is short), then the slice brief you were given. The plan and slices are in section 6 (filled by the architect);
the earlier GL-seam spec is `docs/decisions/pending/item2-renderer-seam.md` (moves to `docs/DECISIONS.md` when landed).

## 1. Spirit (user's words, condensed)

- Everything on this track is **independent of the base game's rendering system** (the vanilla-exact GL renderer).
- **Small differences from vanilla's look are allowed for performance.** The goal is NOT 1:1 with vanilla here; it is to
  keep the **original look and spirit** of the game.
- Fixing vanilla graphical bugs (lighting that is not updated, shading glitches, etc.) is **welcome**.
- What must be avoided: **changing the core look and feel.**
- It is a personal, non-distribution project: the concepts of the projects below may be taken and re-used freely
  (the repo stays private; see memory `repo-private`).

## 2. How this fits the project's hard rules

- The GL renderer stays the vanilla-exact renderer, gated at 0.000 % by the scene screenshots (`screens.py`). Nothing on
  this track may change what the GL renderer draws, unless the user decides it (CLAUDE.md mission: "swappable Vulkan
  renderer (OpenGL stays default)"). Open question Q1 below.
- **The server and the game logic stay bug-for-bug.** Anything that touches game state is out of scope here. In
  particular, a better light engine (Starlight-style) must not change the **server's** light values: they decide mob
  spawning, grass, ice / snow and they are sent in chunk packets. A client-side relight for drawing only is fine. A
  server-side engine would have to be a mod (`docs/decisions/pending/item3-mod-system.md`).
- Every slice keeps the GL scenes at 0.000 % and the oracle tests green (`land.py` verify).

## 3. Requirements

### 3.1 Core
- **Vulkan renderer as the core of this track**, modelled on VulkanMod: https://github.com/xCollateral/VulkanMod.
  Everything in 3.2 and 3.3 is built into our Vulkan implementation, when possible or necessary.
- **Settings**: every variable is customisable, **for now in the launcher only**.
- Later, settings in the in-game menus use a **traditional vanilla style** (the style, not necessarily vanilla's layout),
  and are **not exposed right away**: the user reaches them by going deeper into the menus (e.g. a sub-screen behind
  Video Settings).
- **Build with a future chunk LOD system in mind** (not implemented yet): chunk storage, meshing, culling and draw
  submission must leave room for lower-detail versions of distant chunks.

### 3.2 Additional optimisations (concepts to bring in)
| Project | Concept (architect: verify against the repo and refine) |
|---|---|
| https://github.com/fzzyhmstrs/pc | Particle culling: particles outside the view are not drawn |
| https://github.com/MoePus/Flerovium | (user listed it as an optimisation: read the repo and summarise what it speeds up) |
| https://github.com/txnimc/Redirected | "Redirected Memory" (user's label): memory / allocation optimisation; read the repo |
| https://github.com/Harveykang/AsyncParticles | Particle ticking / building on worker threads |
| https://github.com/PaperMC/Starlight | Rewritten fast, correct light engine. User: it would be great if this fixes the vanilla 1.6.4 bug of dark, not-updated lighting after world generation (client drawing only, see section 2) |

### 3.3 Additional graphical features
| Feature | Default | Notes |
|---|---|---|
| https://github.com/amiralimollaei/not-enough-vulkan | - | more options and improvements for the Vulkan renderer |
| Anti-aliasing: MSAA, SMAA, FXAA, TAA (several, selectable) | **Off** | user: off by default |
| Chunk fading (https://github.com/kerudion/chunksfadein) | **"None"** | configurable fade speeds |
| Dynamic lighting (held / dropped light sources) | Off (assumed, Q2) | must be fast and configurable |
| Anisotropic filtering | Off (assumed: 1.6.4 had none) | levels configurable |
| https://github.com/andrewchik0/fishing-rod-fix | On in Vulkan (assumed: a vanilla glitch fix, Q2) | fishing line drawn from the right place |

## 4. Graphical crossroads: the user decides from screenshots

When an agent reaches a choice the user should make (e.g. "is this look difference worth the FPS?", two shading
options, a fix that changes the look, a default value):
1. Do not block: pick the safer option (closest to vanilla's look) as the working default, mark it provisional, and
   keep going with the rest of the slice.
2. Make screenshots the user can decide from: the **same scene and camera** for (a) vanilla GL, (b) each option; plus
   the FPS / frame time of each. Use the scene tooling (`tools/screens/`, `screens.py`) on the PC when it is free; name
   them `docs/reports/vk-choices/<slug>/<option>.png` (keep PNGs out of git if large; `.gitignore` the folder's images
   and list their paths) and write `docs/reports/vk-choices/<slug>.md`: the question in one line, the options, the
   numbers, the agent's recommendation.
3. Say so in the report ("CROSSROADS <slug>"). The coordinator sends the images to the user (SendUserFile), adds a
   QUEUE row "user decision <slug>", and applies the answer later.

## 5. Open questions for the user
- **Q1**: once Vulkan is good, should it be the default renderer of the user's own builds (personal / friend packages),
  with GL still the vanilla reference? (CLAUDE.md says GL stays default; until answered, GL stays default.)
- **Q2**: defaults not stated by the user: dynamic lighting (assumed off), anisotropic filtering (assumed off),
  fishing-rod fix (assumed on in Vulkan).

## 6. Plan and slices
(Architect, 2026-10-18: to be written. Revise the item-2 spec for these requirements: the GL seam S0-S6 still protects the
vanilla GL path; the Vulkan side no longer needs pixel parity, so it may use a native modern terrain path (VulkanMod-style
indirect draws, LOD-ready) instead of only emulating fixed function. Slices sized S / M with briefs, ordered so that
measurable FPS gains come early, each feature behind a launcher setting.)
