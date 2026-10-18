## D-pending: VK0 research notes - what the linked projects do, and what of it fits the Rust 1.6.4 client

Architect, 2026-10-18. Companion to `docs/CLIENT_PERF_VULKAN.md` section 6 (the plan). Sources: the GitHub repositories (README and
key source files, read with `gh api`), the 1.6.4 reference (`reference/src/client`), the port (`crates/client`, `crates/render-gl`),
`docs/PERF.md` 8.4, 14-16. All projects are modern Minecraft (1.20-26.x, Fabric / NeoForge); nothing is copied, concepts only.

### 1. VulkanMod (xCollateral, LGPL-3.0)

What it is: a Vulkan backend for modern Minecraft. It replaces `GlStateManager` / `RenderSystem` with its own Vulkan layer
(`net.vulkanmod.gl`, `mixin/render/GlStateManagerM`: it *emulates the GL state calls* the game makes) and replaces the terrain
renderer with a native one. The parts read (`render/chunk/**`):
- **Chunk areas** (`ChunkArea`, `ChunkAreaManager`): 8 x 8 x 8 sections (128-block cubes). Each area has `DrawBuffers`: one device-local
  `AreaBuffer` per terrain render type (solid, cutout, translucent) plus an index buffer for translucent quads.
- **AreaBuffer**: one big GPU buffer, sub-allocated in segments (best-fit list, merges free neighbours), grows by >= 1/8 with a GPU
  copy; frees are **deferred** until the frames in flight that may read them are done (`MemoryManager.addToFreeSegment`). Uploads are
  recorded into an `UploadManager` (staging, one batch per frame).
- **Quads bucketed by facing** (`QuadFacing`: +X +Y +Z -X -Z -Y and UNDEFINED): the mesher writes each axis-aligned quad into its facing's
  vertex range. At draw time a section's buckets that face away from the camera are skipped (backface culling per section, on the CPU,
  before submission: about half of the terrain vertices are never sent).
- **Draw parameters** (`DrawParametersBuffer`): per (section, render type, facing) `indexCount, firstIndex, vertexOffset, baseInstance`;
  `baseInstance` = the section's index in the area, which indexes a per-area uniform array of **encoded section offsets** (and a fade
  value). Vertex positions are small offsets relative to the section (`CustomVertexFormat`, a position offset), so there is no per-section
  matrix. Quads use one shared auto-generated index buffer (0 1 2 2 3 0 pattern).
- **Indirect draws**: the parameters are written into an indirect buffer and drawn per area per render type (`vkCmdDrawIndexedIndirect`).
- **Culling**: a per-area **frustum octree** (`FrustumOctree`: the 128-block cube, then 2 levels of 2 x 2 x 2: 64 cells, one byte each:
  inside / outside / intersect), a section **visibility graph** (`SectionGraph`: modern MC's BFS from the camera section through
  open faces, `advCulling` = max direction changes), and a simplified section box test.
- **Chunk fade** built in: `DrawBuffers.updateFadeUniform` writes per section `clamp((now - buildTime) / fadeTime)` into the
  section uniform; the shader fades with it.
- Also: chunk building on worker threads with per-thread builder packs (`ThreadBuilderPack`), a light pipeline for AO
  (`SmoothLightPipeline`, a port of Sodium's), biome tint caching (`TintCache`, `BoxBlur`).
Fits us: all of the terrain design (areas, arena buffers with deferred frees, section-relative compact vertices, facing buckets, indirect
draws, octree frustum, per-section uniform with build time for fade / later LOD cross-fade) and the "emulate the GL calls for everything
else" strategy. Not needed: modern MC's render pipelines / shader packs, the graph culling's direction-change limit (1.6.4 has no
visibility graph; a conservative graph is an optional later slice), Wayland.

### 2. Particle Core "pc" (fzzyhmstrs, MIT)

Particle Core: (a) **frustum culling** of particles before their vertices are built (`ParticleEngineFrustumMixin`: the frame's frustum,
a per-type blacklist of particles that must not be culled), (b) a **particle view distance**, (c) a **cached light** per particle
(brightness looked up once per tick, not per frame: `CachedLightProvider`, `ParticleBrightnessCacheMixin`), (d) **async ticking** of a
particle group when it is large (`ParticleEngineAsyncMixin`: groups over 35 % of the cap tick on `CompletableFuture`s, adds synchronized),
(e) **spawn reduction** by type (a chance 0..1 per particle id; potion particles off; the vanilla ALL / DECREASED / MINIMAL dials).
Fits us:
- (a) exact on the GL path: 1.6.4's `ParticleManager.render` draws every particle of a layer (`ParticleManager.java` 59-104, no frustum
  test). A billboard wholly outside the frustum makes no fragment, and the draw order of the rest is kept, so culling changes no pixel
  (C1's standard). Layer 3 (`renderLit`: explosions, footsteps, pickup) draws with its own GL state: excluded.
- (c) a look change only if the light changes within a tick (it does, by `tickDelta` interpolation of position): Vulkan-side option.
- (d) changes visuals: the port's particle Randoms are shared (`ParticleManager.math` = `Math.random()`, `seeder`), so a parallel tick
  changes the draw order and every particle path. Allowed by the spirit, but the tick costs little at 20 Hz (4 layers x <= 4000): measure
  first, later.
- (e) exact for the Random streams if the particle is still *constructed* (its constructor's `Math.random()` draws happen) and only not
  added; an option, default "all" (vanilla).

### 3. Flerovium (MoePus, LGPL-3.0; Forge 1.20.1 with Embeddium)

"Make rendering faster" (no README). The source (`Config`: `entityBackFaceCulling`, `itemBackFaceCulling`, `reduceTerrainParticles`,
`disableSoundDistanceCull`):
- **Entity model fast path** (`FastEntityRenderer`, `ModelPartMixin`): writes model cuboids straight into the vertex buffer and skips
  cuboid faces that face away from the camera (CPU backface culling of entity boxes before emission).
- **Item fast path** (`ItemRendererMixin.decideCull`): in the GUI only the 1-3 faces a flat item / an isometric block can show are
  emitted; in the world, far items (`m32 < -10`) only their north / south faces; backface culling of item quads.
- **Fast frustum** (`FastSimpleFrustum`): section box test as 5 plane dot products with the box size folded into the plane distance,
  the far plane skipped. Particles: a sphere test instead of the box test.
- **Fewer block-break particles** (`SkipFarTerrainParticle`): no breaking particles beyond 8 blocks or outside a view cone (60 deg near,
  10 deg at 8 blocks).
- Thread-local Random for particles; the local player's entity collisions only; a sound is not started when the channel pool is full.
Fits us: the far block-break skip (an option; it changes which particles exist: Vulkan-track option, default off); the fast section
frustum (in the native terrain cull). Pointless here: entity and item backface culling (our model parts are compiled display lists /
static meshes and GL already culls back faces on the GPU; the CPU emission cost they remove does not exist in our architecture), the
collision and sound changes (game logic / audio, out of scope).

### 4. Redirected (txnimc, LGPL-3.0)

The README is the template's; the code (Forge / NeoForge mixins by "Kasualix") **redirects `Enum.values()` calls** (each clones the
array) to cached static arrays (`CommonValues.DIRECTIONS`, `EQUIPMENT_SLOTS` ...) and replaces linear lookups by maps
(`ChatFormatting.getById`, `EquipmentSlot.byName`). It is a Java allocation / GC fix ("Redirected Memory" fits loosely).
Pointless as such in Rust (enum iteration does not allocate). The idea that transfers: **no allocation per frame in hot paths**. A
counting global allocator in bench builds (`MC_ALLOC_COUNT`) would show per-frame allocations (font strings, F3, tesselator growth,
`Vec` in the particle and entity passes). Listed as an optional small slice.

### 5. AsyncParticles (Harveykang, LGPL-3.0; Fabric / NeoForge 26.x)

(a) **async particle tick** on worker threads with per-class locks so `tick()` and `render()` may overlap, thread-safe wrappers for
the world's entity maps; (b) **GPU vertex transforms**: particles are uploaded as one record each and the GPU builds the camera-facing
quad (the README: this replaced the older async vertex extraction, which is now off by default); (c) particle culling; (d) an async
**light cache**; (e) the texture animation tick delayed by a frame.
Fits us: (b) is the Vulkan-native particle path (instanced billboards: 32 bytes per particle instead of 4 vertices x 32 bytes built on
the CPU every frame). (a) see 2 (d): later, measured first. (e) changes the look by a frame: no.

### 6. Starlight (PaperMC / Spottedleaf, archived; LGPL-3.0)

A rewritten light engine (1.16-1.19; vanilla 1.20 adopted most of it). `TECHNICAL_DETAILS.md`:
- One FIFO queue of encoded entries (position + level + direction flags); **increase**: for each of 6 neighbours the target is
  `level - max(1, opacity)`, a neighbour already at >= `level - 1` is skipped without reading its block; **decrease**: a neighbour
  at <= the target is set to 0 and queued for decrease, a brighter one is re-queued as an increase tagged with its level.
- **Sky light** from sources directly: start above the highest non-empty section and go down through opacity-0 blocks (a heightmap
  skips neighbours already at 15), instead of vanilla's edge checks.
- Chunk edges: block light propagates sources, then an **edge check** pulls light from loaded neighbours; no light into chunks
  that are not lit yet ("no updates unless the chunk exists").
- Vanilla's issues it fixes: many more `getLight` / `getState` calls, lost pending updates (broken light after restarts), light into
  unlit chunks.
The 1.6.4 bug the user means (dark, never-updated light after world generation): the server lights a new chunk with
`generateSkylightMap`, then population (trees, lakes, ores) changes blocks while the neighbour chunks needed by
`updateLightByType` (17-block `checkChunksExist`) may be missing, so the update is skipped; the sky-light "gaps" are fixed only when
the chunk ticks near a player (`relightBlock` / `isGapLightingUpdated`; the client runs vanilla's `ClientWorld.tickChunks` gap pass
too: `World::relight_ticking_gaps`). The wrong values are saved and sent in chunk packets.
Fits us: a **client-side draw-only relight**: an overlay of sky / block light per loaded section, computed with Starlight's
algorithm from the client's block data (1.6.4 has plain per-block opacity: no conditionally opaque shapes, simpler than Starlight),
seeded from the server's values at the edge of the loaded area, updated on block changes. The mesher, the entity brightness and the
particles read the overlay when the option is on; the client `World`'s own light (vanilla's) is untouched, the server is untouched.

### 7. not-enough-vulkan (amiralimollaei, LGPL-3.0; VulkanMod for 26.2)

A port of **Sodium Extra** to VulkanMod ("features that shouldn't be in VulkanMod"). Its mixins: fog controls per environment
(atmospheric, water, lava, blindness, darkness, powder snow) and fog distance, sky / sun / moon / stars toggles, texture-animation
toggles (`MixinTextureAtlas`, `MixinSpriteContentsAnimationState`), particle toggles (fireworks ...), render toggles (beacon beam,
enchanting table book, item frames, paintings, pistons, entity name tags), biome colour blend, light-update toggle
(`MixinLevelLightEngine`), toasts, fullscreen resolution, profiler / FPS overlay, keybinds for options.
Fits us: a "Details" group of launcher settings, each default = vanilla: fog start / density multiplier, sky / stars / sun / moon /
clouds toggles, animated textures on/off (water, lava, fire, portal), name tags, beacon beam; an FPS overlay. Cheap CPU-side
switches in the shared renderers; they change the look only when the user turns them off.

### 8. chunksfadein (kerudion, GPL-3.0; Sodium / Embeddium)

Fade-in and motion animations when a chunk appears (like Bedrock / ChunkAnimator), configurable, works with Sodium and Distant
Horizons. Implementation (not in the README; the Sodium way and VulkanMod's own): a per-section time stamp in the section uniform,
the terrain shader blends the fragment toward the fog / sky colour (fade) and / or offsets the vertices downward (slide) by
`1 - progress`. Opaque terrain is not made transparent (no sorting needed). Fits us exactly in the native terrain path (the section
data carries `first_drawn`), default "None".

### 9. fishing-rod-fix (andrewchik0)

Fixes 14 Mojang reports on the fishing line (MC-6579 FOV, MC-253540 aspect ratio, MC-4490 sneaking, MC-148088, MC-109884 moving, MC-176514
riding, MC-198777 boat, MC-247425 arm swing, ...; some are modern-only: off-hand, swimming / crawling, frozen ticks). In 1.6.4
(`FishingBobberRenderer.java` 42-59) the first-person origin is a fixed view-space offset `(-0.5, 0.03, 0.8)` rotated by pitch, yaw and
the swing; it ignores the FOV option and FOV modifiers (sprint, bow), the aspect ratio, view bobbing and the hand's real position
(the hand pass has its own projection). The third-person origin is `0.35 / 0.85` off the body yaw at eye height - 0.45: it ignores
sneaking, riding and the arm's swing. Fix: take the rod tip from the actual held-item transform (first person: the hand pass's matrices
mapped into the world pass's view and projection; third person: the right arm's model transform). Applies to the shared entity renderer
(CPU), behind an option; the existing `fish_*` scenes are the vanilla reference.

### 10. Anti-aliasing and anisotropic filtering (no project linked)

- 1.6.4 has **no mipmaps** (`atlas.rs`: "no mipmaps, as `TextureUtil.upload`"). With NEAREST and no mip chain, anisotropic filtering
  has nothing to act on. AF therefore comes with an optional **mipmapped atlas** (1.7 style: per-sprite padding against bleeding,
  alpha-preserving downsampling for cut-out leaves). That is a visible look change (less shimmer, softer distance): a crossroads.
- MSAA smooths geometry edges only; cut-out foliage needs alpha-to-coverage to benefit. FXAA / SMAA are post passes (cheap, slight
  blur of pixel-art textures). TAA needs camera jitter and motion vectors (and blurs the pixel art in motion): last, crossroads.
