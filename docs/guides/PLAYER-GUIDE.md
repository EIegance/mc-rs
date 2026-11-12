# Minecraft 1.6.4 RS: player guide

This is a guide to what is different from vanilla Minecraft 1.6.4 in your own version of the game. It is written for
players, not developers. Anything the writer could not confirm from the game's own option list is marked **(check)**.

Contents: 1 the basics, 2 Graphics, 3 Performance, 4 Advanced Performance, 5 Sounds and Voice Chat, 6 Gameplay,
7 Interface, 8 World, 9 Backports, 10 Server options, 11 the big features, 12 controls, 13 weak-laptop recipe,
14 not in this build yet.

---

## 1. The basics

**What it is.** The same game as 1.6.4, rewritten so it runs faster, draws with Vulkan, and carries many optional
extras. With an extra turned off you get the vanilla 1.6.4 behaviour (bugs included). The extras are separate
switches, so you can play it as plain 1.6.4, or as much of the new game as you like.

**Accounts.** Offline accounts only. There is no Mojang or Microsoft login.

**Where the options are.**

- In game: Options, then **Extensions...** is the hub of every extra setting. The Video Settings screen also has a
  **Rust Graphics...** button (bottom right) for the graphics pages, and the Frame Rate and Render Distance sliders
  there are the same settings as in the hub.
- In the launcher: the **Extensions** page lists the same switches, plus the Backports switches (see section 9), which
  the game's own screens do not show.
- On a server: the Server Manager has a page for the server's options (section 10).

**When a change takes effect.** Each setting is one of three kinds.

- **Live**: right now, while you play. Almost every graphics and interface option.
- **Next world**: when the next world or server is opened. Most gameplay and world rules.
- **Restart**: after the next start of the game (or server). The renderer choice, for example.

**Defaults.** Extras that change how the game plays are mostly **on** where they fix or modernise something small
(modern trapdoors, spectator mode, commands) and **off** where they change the game's balance or look in a big way
(enchanting rework, dynamic mob difficulty, coloured light, dynamic lights, distant terrain). Each table below gives
the default as shipped.

**Weak-laptop cost.** In the tables, "None / Low / Medium / High" says what a weak integrated graphics chip pays when
you turn the option up. "Saves time" means turning it on makes the game faster.

**Saving and updates.** Settings are kept between runs. The launcher has an **Updates** tab; it checks for a new
version at start and every half hour, and an update only downloads the files that changed. Your worlds and settings
are never touched by an update. A server that needs a newer game version can offer to send it to you when you join
(section 6, Multiplayer).

---

## 2. Graphics

The Vulkan renderer is the default and the fast one. It needs a graphics card with Vulkan 1.2; if the card does not
have it, the game starts on OpenGL and says so. A few options only exist on Vulkan (they say so below).

### Rendering (Video page)

| Option | Default | What it does and when to change it | Weak laptop |
|---|---|---|---|
| Render Dist. | follows Video Settings | How many chunks are drawn. Vulkan goes up to 32 chunks, OpenGL to 16. The leftmost notch means "use the vanilla Video Settings value". Lower it first if the game is slow. | High |
| Entity Distance | 100% | How far mobs, items and chests are drawn, as a share of vanilla (25% to 400%). Lower to 50-75% on a slow machine; raise it to see mobs far away. | Medium |
| Skin Transparency | off | Half-see-through pixels in a player skin blend with what is behind them. Off is vanilla's solid draw. Turn on for skins that use it. | None |
| Connected Textures | on | Glass, stained glass, panes and iron bars join into one sheet, and a resource pack's connected-texture rules apply. This is one switch for everything that connects. | None |
| Mipmaps | 0 (off) | Smaller copies of the terrain textures so far-away ground and leaves shimmer less. 1 to 4 levels; 0 is vanilla. | Low |
| Anisotropic Filter | off | Keeps ground and walls seen at a shallow angle sharp (2x to 16x). Needs Mipmaps. | Low |
| Anti-Aliasing | off | Smooths jagged edges of the 3D world (not the menus). FXAA and SMAA are filters (cheap); MSAA 2x/4x/8x draws more samples (costly). | Medium |
| Biome Blend | 1 (3x3, vanilla) | How wide an area grass, leaves and water average their biome colour over, 0 (none) to 7. Wider is smoother colour transitions. | Low |
| Entity Shadows | on | The dark blob under mobs and players. Off saves a little time. | Low |
| Rain and Snow | 100% | How solid falling rain and snow look. Lower it to see through weather. | Low |

### Details

| Option | Default | What it does | Weak laptop |
|---|---|---|---|
| Clear Glass in Water | on | Glass under water looks clear instead of getting a water layer over it. Off is vanilla's look. | None |
| Translucent Sorting | on | Water, ice and stained glass are drawn back to front, so you can see one through the other. Off is vanilla. | Low |
| Animated Textures | on | Off freezes water, lava, fire, portals, the compass and the clock on their first frame. | Low |
| Name Tags | on | Off hides name tags above players and named mobs. | None |
| Beacon Beams | on | Off hides the beam above a beacon. | None |
| Chunk Fade-In | off | New terrain fades in from see-through to solid instead of popping in. Blocks you change never fade. | Low |
| Fade Time | 0.6 s | How long that fade takes (0.2 to 2 s). | None |
| Deep View | on | Looking down a hole through the bedrock shows the Deep below it (section 11). Off leaves a dark floor. | Low |
| Dynamic Lights | off | Held, dropped and burning light sources (torches, lava, fire) light up what is around them. Fast moves them 20 times a second; Fancy moves them smoothly. | Low |
| Dyn. Light Strength | 50% | How bright those lights are. | None |
| Cloud Height | 128 | How high the cloud layer floats (128 to 512). Raise it in tall worlds so clouds do not sit inside mountains. (check: which page it is on) | None |

### Fog, Sky and Clouds

| Option | Default | What it does | Weak laptop |
|---|---|---|---|
| Fog Mode | vanilla | Vanilla keeps the original fog. **Preset** uses Fog Start. **Custom Curve** (Vulkan only) uses a curve you draw. | None |
| Fog Start | 0.8 | In Preset mode, where the fog begins as a share of render distance (or Off for none). | None |
| Fog Scale | 100% | Where the fog starts and ends compared to vanilla. | None |
| Edit Fog Curve... | linear | The editor for the Custom Curve mode. | None |
| Depth Fog | 100% | How much the fog colour darkens towards black as you go down; 0% keeps the surface colour. Mostly noticeable in the Deep. | None |
| Sky | on | Off draws no sky planes, no horizon disc and no sunrise glow. | None |
| Stars / Sun and Moon | on | Off leaves them out. | None |
| Clouds | on | Off hides clouds, whatever Video Settings says. | Low |
| Far Clouds | off | Clouds reach past the render distance and fade out at their end instead of stopping in the fog. | Low |
| Far Cloud Dist. / Far Cloud Fade | 32 chunks / 70% | How far the far clouds reach and where they start to fade. | Low / None |

### Distant Terrain

Draws simplified terrain past your normal render distance, so mountains and coasts stay on the horizon. It is a
client-side feature: it uses chunks you have already seen (and, on a server that allows it, chunks the server shares).
It is **off by default**.

| Option | Default | What it does | Weak laptop |
|---|---|---|---|
| Distant Terrain | off | The main switch. | Medium |
| Terrain Distance | 80 chunks | How far it reaches (16 to 256). A server may allow less. | Medium |
| Detail | Balanced | Fast, Balanced or Fine: how small a block may get on screen before a finer level is used. Fine looks best and draws the most. | Medium |
| Terrain Fade-In | on | Distant terrain fades in instead of popping. | Low |
| Distant Fog | Far | Where fog starts when distant terrain is drawn. Far keeps nearby land clear and fogs the last quarter. | None |
| Full Detail Ring / Full Detail Distance | off / 8 chunks | Draws real chunks only close to you and the finest distant level beyond; lighter on weak cards. | None |
| Smooth Skies | on | A soft fog fade at the far edge instead of a hard cut. | None |
| Terrain Cache | 2048 MB | Disk space for the distant terrain you have seen; the oldest regions are dropped when full. | None |

### Shine (light effects)

All **off by default** (look changes). Emissive glow and bloom need the Vulkan renderer for terrain.

| Option | Default | What it does | Weak laptop |
|---|---|---|---|
| Emissive Glow | off | Redstone, lava, glowstone, torch flames, furnace fire and XP orbs stay bright in the dark. | Low |
| Glow Strength | 100% | How bright those pixels stay (0% is vanilla lighting). | None |
| Coloured Light | off | Block light takes the colour of its source: warm torches, orange lava, red redstone, purple portals. | Low |
| Glow Bloom | off | A soft halo around the glowing pixels only. | Medium |

### Fixes

Small corrections to vanilla drawing. Each has an off switch if you prefer the original look.

| Option | Default | What it fixes |
|---|---|---|
| Slab Shading Fix | off | Top slabs and stairs take the light of their open half, as vanilla does not. |
| Fishing Line Fix | OpenGL off, Vulkan on | The fishing line leaves the tip of the rod. |
| Watertight Seams | on | No pixel shows through where two terrain sections meet. |
| Item Model Fix | on | Held and dropped items have no thin gaps along their edges. |

---

## 3. Performance

| Option | Default | What it does and when to change it |
|---|---|---|
| Renderer | Vulkan | Vulkan or OpenGL. OpenGL is the original-exact picture and the fallback. Needs a restart. |
| Performance Layer | on | Chunk generation, meshing and saving use several threads. The game behaves the same. Leave on. Needs a restart. |
| Vulkan Tier | auto | Auto uses the newest graphics-card features where the card can; Baseline never does (try it if the picture glitches); Modern insists. |
| Chunk Self-Check | light | Light checks the drawn sections and heals losses; Off checks nothing; Full checks everything at more cost. |
| Chunk Fill | vanilla | "Fastest" meshes each section as its chunk arrives; vanilla grows the world as a disc around you. |
| Chunks Per Tick | Auto | How many chunks are sent per tick while the world fills in (5 to 40; vanilla is 5). Auto follows how fast your game can mesh them. |
| Far Chunks | on | Terrain past the server's view distance is drawn, up to your render distance, from your saved copy. It is never simulated. |
| Max FPS | follows Video Settings | 10 to 260, or Unlimited. Same cap as the Max Framerate slider. |
| Background FPS | off | While the window is unfocused, draw at most this many frames a second (1 to 60); the game still ticks 20 times a second. Good for a laptop on battery. |
| Uncapped FPS | off | No vsync, no limit, for testing. Costs power and heat. |
| Cull Leaves | off | Fancy leaves skip faces hidden inside the canopy (1 to 4 = how many leaf blocks in front). Saves time in forests. |
| Fog Culling | exact | Skips terrain wholly past the fog's end: Exact only where the picture stays the same (the Nether); On everywhere (the sky shows). |
| Non-Native Rendering | off | Off draws at the window's own size. On lets Render Scale and the upscaler apply. |
| Render Scale | 100% | The world is drawn at this share of the window and stretched to fit (25% to 100%); menus stay sharp. The biggest speed-up for a weak GPU. Needs Non-Native Rendering on. |
| Upscaler | bilinear | How the smaller picture is stretched: nearest, bilinear, sharp bilinear, FSR 1, or TAAU (uses past frames, replaces Anti-Aliasing). |
| Sharpness / TAAU Sharpness | 50% / 70% | How much the sharp upscalers sharpen. |
| Rain | fancy | Fast draws weather over 11x11 columns instead of 21x21; splashes and sounds stay. Saves time. |
| Far Block Chips | on | Off drops block-break chips farther than 8 blocks away. Saves time. |
| Potion Swirls | on | Off drops swirls on mobs and witches with a potion effect. Saves time. |
| Particles (ten sliders) | 100% each | Block Break, Explosion, Smoke, Water and Rain, Potion Swirl, Crit, Portal, Redstone Dust, Flame and Lava, Other: the share of that kind of particle that is drawn. Lower them if fights or farms drop your frame rate. |
| Client Relight | off | Your game repairs stale light itself on servers that do not (file only, no screen). |
| Flight Recorder | on | Keeps the last seconds of the game in memory. F3 plus the capture key (default R), or a crash, writes them to a file you can send when reporting a problem. Low cost. |
| Seconds Kept / Capture Key | 30 s / R | How much history a capture holds, and the letter pressed with F3. |

---

## 4. Advanced Performance

These options change **how** the game gets its picture, not **what** it looks like. They are on (or off) for a
reason; change one only when you are chasing a glitch or a measured slowdown. All are Live unless noted. The ones on
Vulkan only are marked V.

**Chunk loading (all "same chunks, less processor time")**: Raw Local Chunks (on, single-player chunks sent
uncompressed; next world), Toroidal Window (on), Chunk Prep Thread (on; next world), Mesh Inline Cap (on),
Chunk Apply Cap (on; spreads a teleport's chunks over several frames).

**Culling (skipping what you cannot see; every frame stays pixel-identical)**: Occlusion Culling (on with the
performance layer), Particle Culling, Region Culling, Cull Hidden Faces, Entity Graph Culling, Graph Culling (all on),
Graph Culling for OpenGL (off: it makes OpenGL stop matching the original's exact draw calls), GPU Culling (on),
GPU Occlusion Culling (on), Cheap Culling (on; chests, signs, skulls and mobs behind terrain).

**Frame rate**: Frame Limiter (Smooth, which paces frames on a precise timer; Vanilla is the original's sleep) and
Limiter Point (where the limiter waits).

**Optimisations**: Network Decode Thread (on; next world), HUD Cache (on), Parallel Entities (off: worker threads
draw plain mobs), No-Error Context (off; OpenGL only, needs a restart), Lazy Animation (OpenGL off, Vulkan on),
Draw Lists (on).

**Vulkan optimisations (V, all Live)**: GPU Translucent, Near-to-Far Terrain, Compact Vertices, Indirect Entities,
Emulator Thread, Native Model Walk, GPU Model Pose, Cheap Hidden Entities, Cached Clouds, Sky After Terrain and Early
Alpha are on. **Early-Z Terrain is off** (try it on a weak or integrated card: it draws solid quads first).

**Render paths (V, Advanced page)**: Terrain, Particles, Entities, GUI and Text, Sky and Items each take Native
(default, the renderer's own fast path) or Emulated (goes through the old OpenGL-style path, for comparison). Leave
on Native.

---

## 5. Sounds and Voice Chat

### Music and Sounds

All sliders go 0 to 100%, default 100%, and sit on top of Options' own Music and Sound sliders.

| Slider | What it covers |
|---|---|
| Master Volume | Everything, voices included. |
| Music | The background music. |
| Jukebox/Note Blocks | Records and note blocks. |
| Weather | Rain and thunder. |
| Blocks | Footsteps, digging, placing, doors, chests, pistons, fire, water, lava, explosions. |
| Hostile Creatures | Zombies, skeletons, creepers, spiders, endermen, ghasts, blazes, slimes, witches, bosses. |
| Friendly Creatures | Animals, villagers, iron golems, bats, minecarts. |
| Players | Damage, falls, eating and drinking, experience, bows, tool breaks. |
| Ambient/Environment | Cave noises, fireworks, the nether portal. |
| Voice Chat | Other players' voices. |
| Directional Music (off) | Records sound as if they play from the jukebox: panned by its direction and quieter with distance. |

### Voice Chat options

Proximity voice chat (section 11). The game never opens your microphone if Voice Chat is off.

| Option | Default | What it does |
|---|---|---|
| Voice Chat | on | The master switch; off sends and plays nothing. |
| Talk Mode | Push to Talk | Push to Talk holds the Voice Chat key (V); Activation opens the microphone when you speak. |
| Microphone | Default | Which input device (Default follows the system). |
| Activation Level | -50 dB | In Activation mode, how loud you must be to open the microphone. |
| Mic Volume | 100% | Amplifies or lowers the microphone (0 to 400%). |
| Noise Suppression | off | Removes steady background noise; costs a little CPU while you talk. |
| Auto Gain | off | Evens out how loud you are. |
| Voice Quality | 24 kbit/s | 16, 24, 32 or 48; higher sounds better and sends more data. A server may cap it. |
| Mic Test | off | Plays your microphone back through the game (hold the Voice key in Push to Talk). It turns off at the next start. |
| Voice Icons | on | A speaker beside the name of a talking player (red for one you muted), above heads and in the Tab list. |
| Voice Indicator | on | A microphone at the bottom left and who is talking at the top left. |
| Voice on LAN | off | Runs proximity voice for friends who join when your world is opened to LAN. |
| Voice Chat Screen... | n/a | Microphone, mic test with a level meter, talk mode, groups, and the volume and mute of each player. |

---

## 6. Gameplay

### Controls and convenience

| Option | Default | What it does |
|---|---|---|
| Ctrl to Sprint | off | Holding Left Ctrl while moving forward starts a sprint, besides the double tap. |
| Survival Pick Block | on | Middle click in survival brings that block's item from your inventory to the hotbar. Off is vanilla's pick. |
| Command Suggestions | on | Typing a command lists matching commands and arguments; Tab inserts. Off is vanilla's plain Tab completion. |
| Shift-Click to Grid | on | At a crafting table, shift-clicking an item puts it in the crafting grid first. |
| Shift-Click to 2x2 Grid | off | The same for the inventory screen's 2x2 grid. |

### Travel

| Option | Default | What it does |
|---|---|---|
| Instant Travel | on | No "Downloading terrain" screen when you change dimension. |
| Respawn In Portals | on | Dying in a nether portal keeps the death screen so Respawn works (vanilla's button never comes on). |

### Enchanting

| Option | Default | What it does |
|---|---|---|
| Enchanting Rework | off | The rework of the table, anvil and repair costs (section 11). Next world. |
| Illumination Enchant | on | Helmets can get Illumination I to III at the table: a cone of light where you look (Vulkan only). |
| Enchanting Hints | off | With the rework on, the table and the anvil spell out what it changes. Off keeps vanilla's plain text. |

### Mobs

| Option | Default | What it does |
|---|---|---|
| Dynamic Mob Difficulty | off | Hostile mobs grow faster, stronger and smarter with the level of the player they chase (section 11). |
| Snow Golem Damage | 1 | Damage a snow golem's snowball does to mobs it hits (1 is half a heart). 0 is vanilla; a blaze takes at least 3. |
| Enderman Griefing | on | Endermen pick up and put down blocks. Off stops it (as the mobGriefing rule does). |
| Monster Spawn Light | 7 | Hostile mobs spawn only where torch and lava light is at most this. The night sky does not count. 7 is vanilla. |
| Deep Hunt | on | Hostile mobs in the Deep hunt players there from 32 blocks, through walls and light, and never sleep. |
| No Deep Portals | on | No nether portal can be lit below y 0, and the Nether never leads to one there. |
| Dormant Mobs | on | Crammed zombies and creepers that cannot reach their target stop thinking until something changes. Saves server time. |
| Crowd Push Cap | on | Crammed mobs push neighbours less often but harder. Saves server time. |

**Mob Caps** (a sub-page; "per player area" numbers, next world). These decide how many mobs of each kind may live
around a player before natural spawning stops.

| Option | Default (vanilla) | Notes |
|---|---|---|
| Monster Cap | 70 | Raise for more monsters. |
| Split Monster Cap | off | On gives hostile mobs under open sky and under blocks separate caps. |
| Surface Cap / Underground Cap | 70 / 70 | With the split on: low surface keeps farms fast; high underground makes caves more dangerous. |
| Animal Cap | 10 | Passive animals. |
| Ambient Cap | 15 | Bats. |
| Water Mob Cap | 5 | Squid. |
| Deep Mob Cap | on | In a world with a Deep, mobs spawn there only near players in it, and above only near players above. |
| Deep Monster / Animal / Ambient / Water Cap | 70 / 10 / 15 / 5 | Own caps for the Deep. |

### Statistics

| Option | Default | What it does |
|---|---|---|
| Stats per World | off | Each world and server keeps its own achievements and statistics. Off is vanilla's one record per user. |
| Announce Achievements | off | Chat tells everyone when a player earns an achievement for the first time. |
| Stats in Survival Only | on | Statistics count only in survival and hardcore; creative and adventure pause them. |

### Multiplayer

| Option | Default | What it does |
|---|---|---|
| Share My Skin | on | Your skin is sent to the server, which gives it to other players of this game. Off sends nothing. |
| Update From Servers | on | A server that needs a newer game version offers to send it when you join, after asking you. |
| Update Automatically | off | The server sends the update at once on join without asking. It is still checked and you can cancel. |

---

## 7. Interface

### HUD

| Option | Default | What it does |
|---|---|---|
| FPS Counter | off | A small counter at the top left. |
| Link Opacities | off | Moving one of the four opacity sliders moves the other three. |
| Hotbar / Status Bars / Crosshair / Chat opacity | 100% | How solid each is. Chat is on top of Options' Chat Opacity. |
| Idle Fade | off | Hotbar, status bars and crosshair fade out while nothing about them changes, and come back at once when it does. |
| Fade Delay / Fade Time | 10 s / 2 s | How long they stay, and how long the fade takes. |
| Bed Chat History | on | Lines sent from the chat in bed are kept, so Up brings them back. |
| Modern Stats Screen | on | The Statistics button opens a modern screen with tabs and sortable columns. Off is vanilla's. |
| Option Hints | off | Hover hints on the sorting screens, container buttons and vanilla option pages. |
| Ping in Tab List | on | The player list shows each ping in ms beside the bars. |
| Modern Debug Screen | on | F3 is laid out as in modern Minecraft. Off is 1.6.4's debug text. |

### Camera

| Option | Default | What it does |
|---|---|---|
| Zoom Key | on | Hold the zoom key (C, set in Controls) to zoom. |
| Zoom Amount | 4x | Magnification (2x to 10x). |
| Zoom Easing / Easing Speed | off / 5 | The zoom glides in and out. |
| Scroll to Zoom | off | While the zoom key is held, the wheel sets the zoom amount instead of the hotbar slot. |
| Zoom Hides | nothing | What the HUD leaves out while zoomed: crosshair, everything else, or both. |
| Orbit Camera | on | The orbit key (F4) swings the view out to see yourself from every side. |
| Orbit Min Dist / Max Dist | 4 / 24 blocks | How close and far it goes (the wheel zooms it). |
| Orbit FOV | 100% | Lower looks flatter, more like an isometric view. |

### Light Overlay

Shows the light level on blocks a mob could spawn on. Off by default; the key (F9, set in Controls) flips it.
Settings: **Style** (cross, carpet, number, marker), **Radius** (16 blocks), **Red At Or Below** (0 is the modern
spawn rule, 7 is 1.6.4's), **Light** (block light alone, or also sky light less the time of day), **Hide Safe**
(draw only the red marks).

### Inventory Sorting

Off by default. See section 11 for what it does. Rows: **Inventory Sorting** (the master switch, off), **Chests** and
**Inventory** layout (groups, default), **Sort Speed** (fast; use Slow on servers that limit how fast you click),
**Sort Buttons** (off), **Middle-Click Sort** (off), **Edit Layouts...**.

---

## 8. World

| Option | Default | What it does |
|---|---|---|
| World Generation | off | New worlds keep their own world-generation settings and Create World offers presets (section 11, World Studio). |
| Breakable Bedrock | on | A lot of TNT or TNT minecarts break bedrock (see the Deep). |
| Traveller Position Fix | on | Watchers see a player who came through a portal at its real place; vanilla misplaces them for about 40 s. |
| Spectator Mode | on | Adds game mode 3, Spectator. |
| Modern Commands | on | Adds /locate, /setblock, /fill, /clone, /summon and names instead of ids. |
| Modern Trapdoors | on | Trapdoors place on floors and ceilings and need no supporting block. |
| Content Packs | on | Worlds load the packs in their content folder and servers send them to joining players. |
| Custom Art | on | Adds the Easel and Disc Lathe blocks. Off hides them (placed ones keep working). |
| Server Relight | off | The server repairs the stale light vanilla leaves and resends it. |
| Simulation | 7 chunks | Single-player: radius where crops, fire, ice and leaves tick (vanilla 7). Lower it on a weak PC. |
| Server View | 10 chunks | Single-player: how many chunks the built-in server sends (vanilla 10). Lower it on a weak PC. |

---

## 9. Backports

Modern Minecraft features added to 1.6.4. The master switch **Backports** is on, and each feature has its own
switch (all on). These switches live in the **launcher's Extensions page** and the settings file; the game's own
pages do not show them. All take effect with the next world unless noted.

**Fixes and tweaks**

| Feature | What it does |
|---|---|
| Ghast Aim Fix | Fireballs fly at the middle of the target. |
| Silk Mushrooms | Silk touch on a giant mushroom block gives a cap or stem block that places with skin on every side. |
| Ender Chest Sounds | Ender chests have their own opening and closing sounds. |
| Witch Sounds (live) | Witches make idle, hurt and death sounds. |
| Witch Spawns | Witches spawn in the overworld as an uncommon hostile mob. |
| Hoe Speeds | Hoes mine leaves, hay and sponges fast, by tier, and wear out doing it. |
| Axe on Ladders | Axes break ladders at tool speed. |
| Wood Beds | Beds make the wood sound and an axe breaks them at tool speed. |
| Pet Death Messages | A named tamed wolf, cat or horse that dies tells its owner how. |

**Building**

| Feature | What it does |
|---|---|
| Jukebox Automation | A playing jukebox gives redstone power; hoppers and droppers load and unload it. |
| Several Jukeboxes (live) | Several jukeboxes play at once, each from its own place. |
| Floor Buttons | Buttons go on the top and underside of blocks. |
| Buttons on Posts | Floor buttons and levers sit on fences, walls and standing signs. |
| Pane Posts | A lone glass pane or iron bar is a thin post, not a full cross. |
| Minecart Stacking | Clicking a minecart on a rail with a minecart in hand places a second one on it. |
| Spawner Eggs | A spawn egg used on a monster spawner changes its mob and is used up. |
| Re-dye Wool | Crafting any coloured wool or carpet with a dye gives it that colour. |
| Pick Block Data | In creative, Ctrl plus pick block keeps a block's contents and settings. |
| Modern Sponges | Sponges soak up water around them and turn wet; a furnace or the Nether dries them. |
| Redstone Dust Dots | Right-click a lone redstone dust to switch between a dot (powers only down) and a cross. |

**Gameplay**

| Feature | What it does |
|---|---|
| More Statistics | Counts items picked up and dropped, mobs killed, and the modern general statistics. |
| Animals Follow Food | Animals follow a wider range of foods. |
| Arrow Momentum | An arrow keeps the shooter's own movement. |
| Rod Pulls Players | Reeling in a rod pulls a hooked player as well as animals. |
| Explosions Drop All | TNT, TNT minecarts and creepers drop every block they destroy. |
| Modern Fishing | Bite times, junk, treasure and experience as in modern Minecraft. |
| Fishing Enchants | Rods can have Luck of the Sea and Lure. |
| Modern Leads | Leads stretch, break and cut as in modern Minecraft, and can hold a boat. |
| Modern Boats | Steer with A/D, go with W/S, move smoothly and do not break on a bump; one rider, player or animal. |
| Baby Zombie Drops | Baby zombies, zombie pigmen and zombie villagers drop loot and experience as adults do. |
| Gradual Air Refill | Air bubbles refill one by one out of water, not all at once. |
| Dispenser Jukebox | A dispenser facing an empty jukebox puts a disc in and it plays. |

**New blocks**

| Feature | What it does |
|---|---|
| Inverted Detectors | Right-click a daylight detector to invert it (strongest at night). |
| Stained Glass | Stained glass and panes in 16 colours: 8 glass round a dye make 8 pieces. |
| Beacon Beam Tint (live) | Stained glass in a beacon's column tints the beam. |
| Tall Beacon Beam (live) | The beam reaches 1024 blocks up instead of 256. |
| Wither Roses | Mobs killed by a wither leave a wither rose, which poisons with wither on touch. |
| Observers | Send a short redstone pulse when the block they face changes. |
| Stonecutter | Cuts stone blocks into stairs, slabs and walls with one click. |

Other modern touches that have their own switches elsewhere: Modern Debug Screen (F3), Modern Stats Screen, Modern
Commands, Modern Trapdoors, Spectator Mode.

---

## 10. Server options

For people who host a server (the Server Manager has a page for each group). Players do not see these in game.

| Option | Default | What it does |
|---|---|---|
| Extended View Distance | off | Lets view-distance go to 32 (vanilla stops at 15). Costs memory, generation and bandwidth. |
| Max LOD Distance | 0 (off) | Past view-distance, up to this many chunks (0 to 80), clients are sent saved chunks that are never ticked. |
| LOD Server Cache | off | With Max LOD Distance above 0, the server keeps a distant-terrain store for clients that ask. |
| Share Skins | on | Players of this game see each other's skins. |
| Serve Client Updates | on | Clients too old for the server can download the update before joining. |
| Preset / World Height | vanilla / vanilla | The world-generation preset and height (Tall) of a new world (section 11). |
| Voice Chat | off | Proximity voice for the server (see below). A new server profile made by the Server Manager starts with it on. |
| Custom Art | n/a | Limits and fallbacks for uploaded paintings and discs (below). |

**Voice server options.** Voice Port (0 means the same number as the game port; forward UDP as well as TCP on the
router), Talk Range (48 blocks; volume falls to a fifth at the edge), Shout Range (112 blocks; faint, muffled,
echoing), Max Bitrate (48), Groups (on), Cross-Dim Groups (off).

**Custom Art server options.** Who Can Upload (everyone / ops / nobody), Paintings per Player (100), Painting Space
(32 MB), Discs per Player (20), Disc Space (128 MB), Art Store Cap (2048 MB), Operators Unlimited (on), Trash Days
(30), Art Speed (512 kB/s), Painting Detail (64 px per block at most), Longest Disc (360 s), Fetch Timeout (20 s),
and what a painting or disc shows when its file is lost (blank canvas or placeholder or vanilla; silence or a
vanilla record).

---

## 11. The big features

### The Deep

A taller, deeper world. A "tall" world runs from y -128 to y 512 instead of 0 to 256. **Bedrock stays where it was**,
and below it lies a whole extra layer of stone and caves: the Deep. The rest of the world above is as before, and
the extra height lets mountains rise much higher.

What the Deep is like:

- **Dark and different.** Its own darker fog and sky, a floor that fades to black, void dust floating in the open air
  below y 0, and Depth Fog darkening as you go down.
- **Dangerous.** With Deep Hunt on (default), hostile mobs there notice you from 32 blocks, through walls and light,
  and never sleep. Hostile spawns there have their own caps and only happen near players in the Deep.
- **No portals.** You cannot light a nether portal below y 0 (No Deep Portals).
- **Rewards.** The design makes diamonds there slightly more common, but only on blocks open to air, so strip mining
  does not pay and cave exploring does (check: the exact ore rates in a given preset).
- **Getting in.** Bedrock does not break normally. With Breakable Bedrock on (default), a lot of TNT does: about
  five blasts at once beside a block break it, and fewer in a row do partial damage. Only primed TNT and TNT
  minecarts count. The same applies to bedrock in the Nether and the End, and breaking the bottom floor opens the
  void below.
- **Seeing it.** With Deep View on, looking down a hole through the bedrock draws the Deep below.

How to play in a Deep world: in Create World, choose the Deep and Tall options (check: the exact wording; World
Generation may need to be on). An existing world can be upgraded with a one-way step in the World Studio (it makes a
backup first). Dedicated servers choose it with World Height = Tall.

### Voice chat

Proximity voice chat for this game's own client and server. Talk and the people near you hear you, louder when
close, quieter with distance, in the right direction.

- **How to talk.** Hold **V** (Push to Talk, rebind it in Controls), or switch Talk Mode to Activation and just speak.
- **Range.** Normal voices carry about 48 blocks on a default server. A faint, muffled, echoing "shout" reaches further
  (check: how a shout is triggered). Voices stay inside a dimension unless the server allows cross-dimension groups.
- **Groups.** You can create or join a voice group (optionally with a password). Members hear each other at any
  distance. Use the Voice Chat Screen to manage them.
- **Whisper and the voice screen.** Both have a key in Controls that is unset by default; you must bind them.
- **Voice Chat Screen.** Pick the microphone, test it with a level meter, choose the talk mode and set the volume or
  mute of each player.
- **Icons and the indicator.** A speaker beside a talking player's name; a microphone bottom left.
- **Single-player.** Voice runs when you open your world to LAN and turn on Voice on LAN.
- **Server host.** Turn Voice Chat on in the server options and forward the voice port (UDP, same number as the game
  port by default). Where UDP cannot get through, audio falls back to the game connection automatically. The server
  relays audio, so the person who runs it can in principle hear it; use it with people you trust.
- **Quality.** Noise Suppression and Auto Gain are off by default; Voice Quality 24 kbit/s.

### Custom art (paintings and music discs)

Players can put their own pictures and music into a world. The files are stored **on the server (or in your world)**,
and everyone who visits sees and hears them.

- **Easel.** Craft it with sticks around a wool block (a stick frame: sticks at the top, both sides of the middle and
  the bottom corners; wool in the centre). Right-click to open: put a vanilla Painting in (the canvas) with dye, pick
  an image from your computer, choose the size (1x1 up to 4x4, including 3x1, 1x3, 3x2 and 3x3 shapes, plus a
  transparent canvas), crop or fit it, add a title, and press Paint. The output is a **Custom Painting**. Hang it like
  a normal painting. Pixel density defaults to 16 per block like vanilla; a server may allow up to 64.
- **Disc Lathe.** Craft it from a note block over iron-jukebox-iron over planks. Put a **Blank Disc** (coal round a
  flint) in, pick a sound file from your computer, name it, and press Write. The result is a **Custom Disc**: play it
  in a jukebox like any record. It plays for everyone near, and a player who arrives mid-song joins in. Loudness is
  levelled and a file longer than the server's limit (6 minutes by default) is cut with a fade-out.
- **Managing.** The in-game **My Art** list shows your uploads (and `/art mine` lists them in chat). Deleted art
  goes to a trash for 30 days by default, so it can be restored. Servers set limits (counts, space, who may upload).
- **If a file is missing or slow**, the painting shows a blank canvas and the disc is silent (the name still shows),
  then the real art appears when it arrives.
- Vanilla-looking discs: custom discs use the vanilla label patterns and colours.

### World Studio

A separate app (open it from the launcher or the Server Manager) for designing worlds and content. It is the tool
for custom world generation; you never have to edit files by hand.

- **Seed map and 3D viewer.** See the world you would get, with a live flythrough preview, and compare changes.
- **Tweak the world.** Change biome rarity and biome size, place rare regions (mountain ranges, volcanoes, mesas),
  add shore cliffs, formations (pillars, arches, buttes, hoodoos), custom trees, caves and an ore editor with a
  rate-by-height chart and an ore statistics tool.
- **Content.** Make or import content: new entities based on existing ones with their own textures and spawn rules,
  new biomes, structures imported from schematic files (with their chests and signs), loot tables, and textures.
  Everything is saved as one pack file that can be added to a world, a server or the library.
- **Getting changes into a world.** Turn on World Generation, close the world, then in Singleplayer press **Edit**
  on it and **Enable custom world gen...** (a backup zip of the world is made first). Open the world in the Studio,
  change the settings, press **Apply to this world**. Chunks that already exist keep their terrain; new chunks
  follow the new settings and blend into the old ones at the border. Use **Activate previous** to go back. On a
  running server the Studio can **Publish** to it, and joining players receive the packs automatically.
- **Presets.** Create World offers presets (a server's World Gen option picks one for new worlds):
  Vanilla, Large Biomes, More Mountains, Rare Diamonds, Wild Caves, Tall Mountains, Beta 1.7.3 (the old terrain),
  Chalk Coasts (white chalk cliffs and sea stacks), Grand Range (a Teton-style mountain range with a calm valley),
  Volcanoes, Frontier (mesas, buttes and dry grassland), Beta Lands (regions of Beta terrain), Wonders (several of
  these together), More Biomes (meadows, highlands, bayou, karst, old-growth taiga, shoals, glacier coasts, salt
  flats), Fjordland, Lush Grottos, Lava Tubes, Echoing Chasms, and Wonders+ (everything). Several have a "tall"
  version for tall worlds.

### Enchanting rework

An optional rework of the enchanting table, the anvil and repair costs. **Off by default** (turn on in Gameplay; next
world; a server turns it on in its options). With it off you get vanilla 1.6.4 exactly.

- **Cheaper, but needs lapis.** Offer level 1 costs 1 XP level and level 30 costs 10 levels (in vanilla a level-30
  offer needs and takes 30). Lapis lazuli comes back: 1, 2 or 3 lapis for the first, second and third option.
- **Better rolls.** More than one enchantment is much more likely at the top, and a single weak one is rare.
- **Beyond the maximum.** Rarely (about 1% for +1, 0.1% for +2) an enchantment comes out above its vanilla maximum.
  Those levels show in purple in the tooltip.
- **Books are deliberate.** The table does not take books by default; getting a good book is harder than getting good
  gear, so the anvil is the way to use them.
- **The anvil.** There is no "Too Expensive!" limit any more; a high cost stays payable if you have the XP and
  materials. Repair cost grows the more you repair, but slower on exceptional items. Merging two enchanted items is
  allowed and adds a growing "merge debt". A rename costs a flat 1 level and is never affected by the rest.
- **Unbreaking and hoes.** Unbreaking can roll on any damageable item (as in modern), and hoes are enchantable
  and repairable.
- **Hints.** Turn on Enchanting Hints for tooltips that spell out the lapis, the cost quote, and refusals.
- **Tuning.** Every number is in a settings file with a comment on each key (the Server Manager has a page for it).

### Dynamic mob difficulty

An optional system where hostile mobs scale with the **experience level of the player they are chasing**. **Off by
default** (Gameplay, next world, or the server options).

- Mobs never gain health, so familiar hit counts stay. They gain speed (up to about +25%) and damage (up to about
  +50%), on a curve that flattens around level 60 and never hard-caps.
- Abilities unlock at levels (these are the defaults): detection range grows from level 20 (up to +16 blocks); mobs
  track you through walls from 25; they try parkour (jumping gaps and blocks) from 30; skeletons aim better from 30;
  creeper explosions grow slightly above 30; creepers lunge at you during the fuse from 35; skeletons fire
  three-shot bursts from 45.
- It applies to eleven mobs (zombie, skeleton, wither skeleton, creeper, witch, spider, cave spider, silverfish,
  zombie pigman, blaze, enderman). Creative players and dead players give no bonus, and a mob loses its bonus when
  it loses its target.
- **Operators** have `/mobdifficulty`: `exempt add|remove|list <player>` (an exempt player always meets vanilla mobs),
  `info [player]` (shows level, bonuses and unlocked abilities) and `reload` (re-reads the settings file).
- Every number and every ability has a switch in a settings file (comments on each key); the Server Manager has a
  page for it.

### Inventory sorting

Off by default (Interface > Sorting). It works on any server because it uses only ordinary inventory clicks.

- **Sort.** Press **R** while the mouse is over your inventory or a chest and that section is sorted. A chest is sorted
  by group (23 item groups, ordered like a colour wheel, tiers in order) and can also be Rows, Columns or Group
  Columns. Your own inventory follows slot rules: for example the hotbar holds the best tool of each type.
- **Deposit.** **G** deposits your items into the open chest (check: exactly which items it moves; the Edit Layouts screen sets which slots it leaves alone).
- **Buttons.** With Sort Buttons on, the chest and inventory screens get small buttons: left click sorts, Shift stacks
  or restocks, right click remembers the chest. The wheel over a button cycles the layout.
- **Middle-Click Sort** (off) sorts what the mouse is over with the middle button (in creative a stack under the
  mouse is still copied).
- **Edit Layouts...** is a screen where you decide what each inventory slot should hold and which slots a deposit
  leaves alone.
- **Sort Speed.** Fast / Normal / Slow; use Slow if a server kicks you for clicking too fast.

### Modern backports

See section 9. The headline ones: modern boats and leads, modern fishing, stained glass, observers, the stonecutter,
sponges, floor buttons, the daylight-detector invert, jukebox automation, witches, the modern F3 screen and stats
screen, spectator mode and modern commands.

### Spectator mode

Game mode 3. `/gamemode spectator` (or `sp` or `3`). You fly through blocks, are invisible to others (they see you only
in the Tab list, grey), touch nothing, take no damage except from the void, and have no hunger. The wheel sets your fly
speed. Hotbar and status bars are hidden. (Not yet: clicking a mob to spectate through its eyes.)

### Modern commands

Operators get `/locate` (villages, strongholds, mineshafts, fortresses, temples, witch huts, and biomes: it prints
where and how far), `/setblock`, `/fill` (up to 32768 blocks, modes include hollow and outline), `/clone`, and
`/summon` for any mob with optional data (names, health, riders). `/give`, `/effect` and `/enchant` accept names (like
`diamond_sword`, `speed`, `sharpness`) instead of ids. `/kill` can take a target. Tab completion offers the names.
The Command Suggestions option lists matches as you type.

### The Illumination enchantment

A helmet enchantment (I to III) from the enchanting table: a cone of light shines where you look, so you can see in
caves without placing torches. Vulkan renderer only; on by default.

### Biome atmosphere, not yet playable

Biome atmospheres (custom particles and fog per biome) are in design: their data format exists but nothing visible
ships yet (check).

---

## 12. Controls

| Key | What | Notes |
|---|---|---|
| C | Zoom (hold) | Rebind in Controls. Options in Camera. |
| F4 | Orbit camera | Swing out to look at yourself. |
| F9 | Light overlay | Shows spawnable light levels. |
| R | Sort | Inventory or chest under the mouse; needs Inventory Sorting on. |
| G | Deposit | Needs Inventory Sorting on. |
| V | Voice (hold) | Push to talk. Whisper and Voice Chat Screen keys are unset until you bind them. |
| F3 + R | Save a flight record | The letter is configurable; used when reporting a problem. |
| Left Ctrl + forward | Sprint | With Ctrl to Sprint on. |
| Middle click | Pick block | In survival with Survival Pick Block on. |
| Wheel | Fly speed | While spectating. |

---

## 13. A recipe for a weak laptop

1. Keep the renderer on Vulkan if it starts; otherwise OpenGL.
2. Lower Render Dist. (8 to 12 chunks), Entity Distance (50-75%) and Simulation and Server View in single-player.
3. Turn Render Scale down (75%, then lower) with Non-Native Rendering on and the Sharp Bilinear upscaler.
4. Leave Anti-Aliasing, Dynamic Lights, Shine bloom and Distant Terrain off. Turn on Cull Leaves and Fast Rain, and turn Entity
   Shadows off, if you still need frames.
5. Lower the Particles sliders (Explosion, Smoke, Block Break) and turn off Far Block Chips and Potion Swirls.
6. Set Background FPS (for example 15) so the game idles when you alt-tab.
7. In Advanced Performance, try Early-Z Terrain on a weak or integrated card; leave the rest.
8. Keep Performance Layer on.

---

## 14. Not in this build yet

These are planned or designed but not shipped as options; do not look for a setting yet (check each against the build
you have): mouse gestures in containers (drag to collect, wheel to move items), a ragdoll collapse key, replay
recording, a spawn "sonar", biome atmospheres (particles and fog), and spectator camera features such as riding a
mob's eyes.

---

*Latest build recorded: 0.7.8. The version number grows with each build; the launcher's Updates tab shows what is new.*
