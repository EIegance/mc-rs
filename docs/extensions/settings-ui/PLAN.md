# Settings UI rework (SET-UI) - plan

User, 2026-10-31 (screenshot of a "Graphics: Advanced" page): the settings tree is still hard to go through. The new
layout: **many categories on one page**, each row = the control on the left and a **description beside it**.

## The user's decisions (2026-10-31)
| Question | Answer |
|---|---|
| Scope | **All our extension settings** (the whole Extensions tree). Vanilla's Options / Video Settings screens stay vanilla. |
| Pages | **A few big pages**: e.g. Graphics, Performance, Gameplay, Interface, Backports, World - each one long scrolling page with yellow category headers (like "Rendering", "Quality", "Display"), a way to switch pages (tabs/buttons), and a search box. |
| Cost tags | **On graphics/performance rows**: a coloured tag before the description - "No cost" / "Low cost" (green), "Medium cost" (yellow), "High cost" (red), "Saves time" (green) - from measured costs on a weak iGPU where we have them; gameplay rows show the description only. |
| Descriptions | **Always shown** beside the control on these pages (replaces the earlier "vanilla text, hints off by default" rule for these pages; vanilla screens unchanged). |

## Design notes
- Driven by the settings registry (`crates/mc-settings/src/registry.rs`): each row already has a page and a hint; add a
  `category` (header within a page) and an optional `cost` tag; the in-game pages, launcher and server manager keep being
  generated from it (the launcher's Extensions tab can follow the same layout later).
- Layout like the screenshot: scrolling list, headers in yellow, control ~40 % width, wrapped description to the right,
  "Done" at the bottom; settings apply live as today.
- The 12-controls-per-page limit goes away for these pages (they scroll); the registry tests change accordingly.
- Search filters rows across all pages by label + description.
