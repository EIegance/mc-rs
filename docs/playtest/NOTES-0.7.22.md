# User playtest notes on 0.7.22 (2026-11-26)

Verbatim summary of the user's notes (9 screenshots in chat; described below). IDs are the QUEUE rows.

## LOD (overall: "getting better, but still nowhere near the look and performance of Voxy or Distant Horizons; mainly the visual side now, performance later. Flickery, distracting, blocky; maybe adopt DH's algorithm for the most distant terrain")
- Good: LODs generate faster with better quality; seams much better; grass sides now coloured.
- PT22-L1 LOD grass is slightly darker than the grass in real chunks.
- PT22-L2 Shading too dark at distance, most visible on distant deserts ("like it's all in shade"), but right when zoomed in (level-dependent light).
- PT22-L3 Fewer holes, but whole gaps where real chunks border the LOD, and much flicker. Screenshots: big holes along the real/LOD border showing sky and black cut-open cave insides (dark stone, lava specks), a straight-edged rectangle of missing terrain next to real chunks.
- PT22-L4 "The LODs forget they were already generated in fine detail and constantly rebuild themselves" (flicker).
- PT22-L5 Shimmer / strong moire at distance, worst on snow layers; snow shimmers a lot when moving up and down; stable only when zoomed.
- PT22-L6 Distant chunks still too blocky / low detail in a distracting way (screenshot: far mountains as huge translucent pastel boxes in the fog).
- PT22-L7 Still no tall grass in the LOD (setting enabled). Idea: extend the real chunks' tall grass and dither the grass in separately from the terrain to reduce its pop-in.
- PT22-L8 LOD tree leaves noticeably lighter and different from real trees: fake proper leaf shading.
- PT22-L9 Sometimes off-grid, "multiple types inside each other" (overlapping levels / boxes).
- PT22-L10 Water: fine when fully loaded; seams during loading (stretched textures next to detailed ones). Idea: always tile the 16x16 water texture on LOD water at any level (it is a flat plane). Screenshot: a straight light line across a lake.

## Ragdoll ("physics look very nice")
- PT22-R1 Start from the body's current pose and momentum (seamless): walking then ragdoll = fall over mid-walk carrying the momentum; today it resets to a standing pose and falls back.
- PT22-R2 Arms clip into the body too much.
- PT22-R3 Exiting a ragdoll gets you stuck in the block below.
- PT22-R4 Survival big fall: damage on every hard impact (the first one, more when bouncing high / down steep slopes), not only on the second contact.
- PT22-R5 Floating in water is great but flops around a bit too much; cannot exit the ragdoll in deep water.
- PT22-R6 Ragdoll from a height into water: freezes briefly above the water, client/server desync.
- PT22-R7 A tiny bit more weight; subtle collision sounds by the block hit.

## HDR
- PT22-H1 The base SDR-to-HDR mapping is poor and washed out (low contrast), hard to judge the highlights. Wants a simple calibration screen (look for a very good open-source one to rewrite).

## New bugs
- PT22-B1 Chickens walk around with their wings constantly flapping.
- PT22-B2 Glass under water: from some angles the water effect is missing on the glass in spots.
