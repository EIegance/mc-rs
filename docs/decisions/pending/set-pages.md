# SET-PAGES: the full settings pages

Status: pending (builder decision; the user may overrule).

## Layout now
- Video: Fog..., Details..., Sky & Clouds..., Fixes... (nav) and the controls Render Dist., Entity Distance,
  Rain and Snow, Skin Transparency, Connected Tex., Mipmaps, Anisotropic Filter, Biome Blend (OpenGL: Render Dist. of OpenGL, the same set minus the Vulkan-only rows).
- Sky & Clouds (new, child of Video): Sky, Stars, Sun and Moon, Clouds, Far Clouds, Far Cloud Dist., Far Cloud Fade (7 rows, file order kept).
- Details (child of Video): Anti-Aliasing, Dynamic Lights, Animated Textures, Name Tags, Beacon Beams, Chunk Fade-In, Fade Time, Fade Slide.
- Fixes (child of Video): Slab Shading Fix, Fishing Line Fix, Watertight Seams, Item Model Fix.

## Decisions
1. Video at 12 counts its nav buttons, so the new "Sky & Clouds..." button made it 13 with Vulkan. `dynamic_lights` moved
   from Video to Details to keep Video at 12 (Vulkan). Alternative: `skin_transparency` to Details; the choice is a page
   assignment only.
2. Chunk fade rows moved to Details (room there: 8 of 12 under Vulkan), not to a World Effects page.
3. Keys, defaults, apply modes, the SETTINGS order (file order, samples, store headers) are unchanged. The store's
   `# [Page]` header for clouds is now `# [Sky & Clouds]`.
4. The new page sits after Details in PAGES, so the Video nav order is Fog, Details, Sky & Clouds, Fixes.
