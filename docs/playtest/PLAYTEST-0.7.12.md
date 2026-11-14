# Playtest 0.7.12 - everything since 0.7.8 is untested

You last tested 0.7.8. Nothing from 0.7.9, 0.7.10, 0.7.11 or the batches since has been played by you, so treat all of it as untested.
Tick a box when it works; write what you saw when it does not. **[2 PCs]** needs a second PC or window, **[old client]** needs 0.7.8 or vanilla 1.6.4,
**[server]** needs the dedicated server or Server Manager. Settings are named as the in-game page shows them; defaults are in brackets.
"Fix in progress" items are being rebuilt right now: if the build you get predates the fix, note it and skip.

## 1. Before you start
- [ ] Install the 0.7.12 build (the launcher / title screen says 0.7.12). It is the first build with the fallbacks (section 10): the **rollback floor**.
- [ ] **Back up every world you care about first** (copy the folder). This build writes chunk files 0.7.11 and older cannot read (zstd), and stamps worlds with the build number (section 9).
- [ ] Make a **new default survival world with villages** (note the seed), a **new Superflat creative world** for villager tests, and open your **old main world** once to see it still loads.
- [ ] Check settings: Villagers page (Villager Overhaul + 8 sub-rows [all on]); Villager Workstations [on]; Smooth Mob Movement [on]; Tick Only Held Chunks [on]; Server Hardening [on]; Newer World Warning [on]; Sonar Block [off, leave off]; Extended View Distance [off; section 8 turns it on].
- [ ] Most world rules apply to a **new world only**: create new worlds after changing them.
- [ ] Note your PC (CPU, GPU, RAM) and your usual render distance.

## 2. Villagers (Villager Overhaul, alpha 2)
Unemployed villagers claim a workstation within 48 blocks (+-8 high), then level up from needs (home, food, company, freedom, work area). Build in Superflat creative, peaceful,
`/gamerule doDaylightCycle false`. Never `/time set` during a test (it resets the day counter): use `/time add`. Right-click a villager for trades + the Needs tab; right-click a Ledger for the village.
- [ ] Villagers page lists Villager Overhaul, Needs & Levels, Village Economy, Village Happiness, Guards, Guard Patrols, Cleric Magic, Village Life, Hostile Villages, all on.
- [ ] **Jobless spawn** (fix in progress): villagers spawn unemployed in the default look (small chance of nitwit) and change clothes when they take a job.
- [ ] **Trading screen** (fix in progress): modern 1.14 layout: offer list on the left, payment slots + arrow on the right, level name and progress bar on top; red X = sold out; tooltip "Stock n/m"; clicking a row fills the payment from your inventory.
- [ ] A workstation near an unemployed villager: within ~10 s it walks there and takes the matching job. One 50 blocks away or 9 above is ignored; one in a glass tower with no path is released after ~60 s.
- [ ] Break the workstation of a villager that never traded: it goes jobless. After one trade it keeps the job and only takes the same type.
- [ ] Your old world: old villagers show only the Needs panel until they get a workstation; Villager Overhaul off gives their exact old trades back.
- [ ] Village kit in a new world (`/locate village`): bell on the well, a bed per villager, lectern in the library, blast furnace/grindstone in the smithy, brewing stand in the church, smoker in the butcher shop, composter at the field.
- [ ] **Day schedule** (fast day: `/time add 2000`, wait 30 s; `add 7000`, wait; `add 2000`; `add 1000`; `add 11900`): work 2000-9000 (farmers harvest and replant), gather at the bell 9000-11000, eat, sleep lying in bed from 12000.
- [ ] **Needs tab** (read ~10 s after dawn): no bed = cross; room 3x4 floor 3 high = Space tick (12/12); 2x2 room = "Home too small 4/12"; 50 carpets alone = Decor 1/2, add one potted flower = 2/2; 1 bread = Food tick, two carrots = cross.
- [ ] Freedom: a villager walled into a 1x1 cell, or a house whose only exit is a fence gate or iron door = cross; wooden door or open gap = tick. Break the bell = Social cross for all.
- [ ] Role area: lectern + 10 bookshelves within 5 blocks = librarian basic tick (9 = cross); farmer with 24 farmland, 16 planted = tick.
- [ ] **Levels**: a librarian with all needs met gets Apprentice after 1 good day (2 new offers), Journeyman after 2 more, Expert 3, Master 5 (11 days). Break the bell: "2 days left before losing..." warning, angry particles, level lost on the 3rd bad day.
- [ ] `/time add 72000` gives at most one day of progress. Flying 20 chunks away for 2 days changes nothing (unloaded villages do not age).
- [ ] **Prices**: a stranger pays +50 % (9E bookshelf = 13E); buy out a book = red X "Stock 0"; reopen the world: same offers, still sold out; new offers every 2nd day. Village size changes price (+0 % at 10 adults, +30 % at 25) and the panel says so.
- [ ] **Mourning**: kill a villager: "mourning -30 % for 7 days", stock x0.7 at the next re-roll. A zombie kills one at night: mourning; cure it (splash Weakness + golden apple): comes back with its job at level - 1.
- [ ] Breeding: two adults with 4 bread each and a free bed within 48 blocks = a baby; no free bed = none.
- [ ] **Guards**: a guard post claimed by a villager = guard (leather + wooden sword, 20 health); patrols dark spots at night, fights zombies/skeletons/spiders/witches, ignores creepers, goes home under 40 % health; morale 50, +10 per kill, -15 per dawn.
- [ ] Armorer L4 with an anvil, 3 furnaces and water (or iron in a chest next to the blast furnace): guards upgrade to iron at dawn; no ingots asked for when water is there.
- [ ] **Patrols**: 7 guards with morale >= 30 near the bell at 11900 (a `/time set 11900` here is fine): at 12000 they muster, split into 2 patrols with a Centurion (large red crest) and an Optio (small crest), march out at 13000 and come home at dawn.
- [ ] **Ledger**: place in a 5x8 roofed room with a bell within 16 blocks: a villager becomes the Consul; you join and become King; rename the village; Guards tab lists rank/patrol with Move, Pin sector, Garrison, Rename buttons; members see it read-only.
- [ ] Cleric L2+ splashes slowness/weakness at a daytime zombie; L4 cleric follows a patrol at night and throws healing/strength.
- [ ] Bell chest: a chest or barrel by the bell is filled by farmers/fishers/butchers at 9000 and hungry villagers eat from it. A butcher with 2 cows breeds to 5-6 and culls extras (never your own named cows).
- [ ] A better 3x4 decorated room with a free bed: a villager from a worse home moves in within 2 dawns.
- [ ] Events: funeral at the bell after a death (cleric living); 20 adults + 6 professions + Ledger + happiness >= 50 = title "X is now a Town"; feast/festival with fireworks at happiness >= 75 and 3 food kinds in the bell chest; alarm: a zombie inside the walls at night makes a villager ring the bell 3 times.
- [ ] **Hostile village** (about 1 in 20 new villages; try a few seeds or `/tp` along a line): 4 skulls on the well, dark-red bandits attack you, a vault with an iron door. Kill all bandit guards: "Village conquered" and the vault chest fills; a cured bandit stays passive.
- [ ] **[2 PCs]** the second player is a stranger (+50 %); sold-out stock is shared live; a stranger can view but not edit the Ledger; King adds a member = member prices.
- [ ] Each of Guard Patrols / Cleric Magic / Village Life / Hostile Villages off in a new world = that part gone; master off = vanilla villagers, 1.6.4 trading screen.
- [ ] Saved and reloaded village keeps levels, offers, stock, morale, mourning. A 30-villager village at dawn: no visible hitch.
- [ ] Not bugs (stubbed): the Centurion gives no targets, the bell uses a pling, pose/held-item offsets not final, alpha 3 (repairs, weddings, raids).

## 3. Workstation blocks (Villager Workstations [on], Backports > New Blocks)
- [ ] Creative inventory has composter, barrel, blast furnace, smoker, cartography table, fletching table, loom, grindstone, smithing table, kiln, butcher block, guard post, Ledger, bell; none purple.
- [ ] **Kiln** (fix in progress): right in inventory, hand and as a drop; the placed kiln has collision.
- [ ] **Grindstone** (fix in progress): front face on front AND back, sides only on the sides. **Composter**: your textures on sides, bottom, top. **Loom**: top texture turns with the facing and lines up with the front.
- [ ] **Barrel** (fix in progress): a plain full block, 27 slots, no chest drawn inside; bands line up on all six facings; right-click with a block in hand opens it (no block placed).
- [ ] Survival crafting works with the 1.14 recipes; composter fills from seeds/leaves and gives bone meal at 8; blast furnace (ores) and smoker (food) smelt twice as fast; the bell rings and villagers walk to it.
- [ ] Easel and Disc Lathe, stained glass and sponge show your own textures. Villager Workstations off = those blocks and recipes gone.

## 4. Gameplay fixes and crashes to try
- [ ] Light TNT inside a Nether portal: no crash. TNT, creepers, beds in the Nether next to chests/maps/frames: no crash. A TNT chain credits the right player.
- [ ] An item frame with a map, then use a portal / join someone in another dimension: no crash. `/time set -1000`: no crash.
- [ ] Spawners with odd contents, a snow golem spawner, and a hand-edited player file: world still loads.
- [ ] Fishing: cast, then change dimension / leave the chunk / lose the dragon part: no crash, bobber just vanishes.
- [ ] Ender dragon: hit her head and wings, fireballs can be hit; the boss bar shows a custom name if renamed.
- [ ] Flowing water no longer pushes you while flying. Tripwire hooks (stone behind them) give the right signal.
- [ ] Containers: a chest/horse/villager/minecart gone while its window is open leaves you empty slots, no crash, no dupe. Brewing stand takes a whole stack; anvil rename accepts spaces; carrot on a stick keeps its tag.
- [ ] Dupe Fixes [on, Backports > Fixes]: a chest minecart emptied twice through a portal no longer dupes.
- [ ] Creative: armour right-click keeps the stack in hand; map centre right; dyed leather armour keeps its colour worn, in hand, dropped, with a "Dyed" tooltip.
- [ ] Tooltips: enchanted book lists every stored enchantment; firework rocket/star lines; Lore before modifiers; Map #n; durability line with F3+H.
- [ ] F3 combos H, F, P, A like vanilla; F1/F5 do nothing while a screen is open; chat Hidden: T and / do not open chat; F8 gives the cinematic camera.
- [ ] Hopper bowl [Backports]: mobs killed in a small chamber no longer have their drops pushed out; hoppers below collect them.
- [ ] Sleep Announcements [on]: chat says who got into bed and how many sleep. Dry Nether and End [on]: no rain there after the world starts in rain.
- [ ] Command suggestions: type `/gi` - coloured arguments, a red invalid part, an error line, inline completion, mouse click on a suggestion. Commands of an extension that is off are unknown.
- [ ] Boats and bats and animations look the same as before (sin/cos is now host independent; should be identical).

## 5. Mobs and animals
- [ ] **Smooth Mob Movement** [on]: a big pen (100+ cows or zombies) no longer walks through fences and snaps back (best on a server). **[server]**
- [ ] Horses: name tag and lead work; love mode ends when the animal is hurt; a calf follows a mooshroom. A tamed wolf bites like vanilla; doMobLoot off stops mob XP.
- [ ] Spawning: witches only in real huts on Superflat; `/setworldspawn` sets it in all dimensions; hostiles still spawn in dark caves as before.
- [ ] Tick Only Held Chunks [on, Mobs page, new world]: at server view distance 4-6 lightning and snow still happen near you; off = vanilla radius, more chunks stay loaded.
- [ ] Ragdoll: bind the key in Controls (unbound by default); you collapse limply, any move key gets you up.
- [ ] Mob farm still kills as before (dormant mobs and crowd push cap on); Deep mobs still path below y 0.

## 6. Redstone and world
- [ ] A contraption you trust (pistons, observers, comparators, hopper lines, tripwires) works as on 0.7.8. A piston pushing a crystal into the End portal: no crash.
- [ ] Beacons in a tall/Deep world: reach follows the world height; the beam is tall and tinted by stained glass.
- [ ] **Autosave**: play 20 minutes with a farm running; the periodic save is a short blip, not a freeze; quit and reload: your latest builds and chests are all there. `/save-off` stops saving and chunk unloading, `/save-on` resumes.
- [ ] Portals: go Overworld <-> Nether several times with items and a boat; nothing vanishes and nothing freezes after a trip.
- [ ] Terrain presets (Structures > World Generation must be on, Create World presets): Jagged Peaks, Stony Peaks, Peaks+Valleys, New Lands, Winding Caverns, Cheese Hollows, Underground Rivers, Cathedral Halls (some with tall variants). Fly around one: no see-through unloaded gaps, rivers sane.
- [ ] Ruins: Surface Ruins [on] and Deep Ruins [on, new Deep and Tall world] - find one of each.
- [ ] Superflat End island decorates; a Nether fortress respects Generate Structures = off.
- [ ] Sonar Block [off]: no recipe, no block in the creative list.

## 7. Performance (compare 0.7.8 or 0.7.11, same PC, same world and spot)
Press F3 and write the numbers down.
- [ ] Standing at spawn at your usual render distance: fps, tick ms, memory. Old ___ / new ___.
- [ ] Flying fast over fresh terrain for 10 s: lowest fps and the worst hitch you notice. Old ___ / new ___.
- [ ] A big farm or 300+ mobs, and a ~50 block TNT chain: fps, tick ms, any freeze?
- [ ] Graphics Card Test (Video/Performance options): run it once, note the class it reports. Early-Z Terrain [auto] and Pipeline Cache [on, Performance > Advanced > Optimisations]: first start may stutter once, the second start should be smoother; same picture either way.
- [ ] Loading chunks (new world, join a server): feels faster (chunks use zstd; the client inflates ~4x cheaper).
- [ ] Task Manager RAM/VRAM after 10 minutes of flying: no steady climb (memory-leak fixes).
- [ ] The scripted numbers (stress suite) are the coordinator's job; the baseline table is `docs/perf/STRESS-HISTORY.md`.

## 8. Graphics, LOD, render distance 80
- [ ] Vulkan is the renderer (GL only as a fallback with a message).
- [ ] **Distant terrain (LOD)** on: at the edge of loaded chunks the grass/leaf colours match the real chunks (biome tint), foliage edges are soft, water fills, no big see-through holes. Terrain From Seed [on] shows unvisited land.
- [ ] **Extended View Distance** on (new world): Render Dist. goes to 80 (shows "~N GB" above 32), Server View to 80. Try 48 and 80 in single player: distant mountains do not flicker or z-fight. Note fps and RAM at 32 / 48 / 80.
- [ ] Biome Atmosphere [off, Graphics > Atmosphere]: on + Atmosphere Particles (auto/low/medium/high) with a pack that brings particles: drifting mist/spores/leaves.
- [ ] Mouse Tweaks [on]: drag across slots to spread/collect, shift-drag, wheel moves items.

## 9. Server and Server Manager **[server]**
- [ ] Dedicated server writes `server.log` with time stamps (Log Time Stamps [on], Server page, restart); the manager's console has a clock toggle and a hover tooltip / clock column for the lines.
- [ ] Server page has Connections per IP [32] and Login Timeout [60 s]: the 33rd connection from one address is refused (loopback exempt).
- [ ] Server Hardening [on]: speed/teleport hacks and block uses 16+ blocks away are refused; books over 50 pages refused. Normal play (building, riding, pearls) is not blocked.
- [ ] **World build stamp**: save a world, then open it with an older build: no prompt. A world saved by a **newer** build than the one you start asks "Open / Back" ("Back it up first"). Dedicated `refuse-newer-world=true` stops the server instead.
- [ ] Sort Assist [on]: sorting a chest from a Rust client is one step, no lag.
- [ ] The 900-tick autosave on the server shows no stall in the console.

## 10. Multiplayer, old clients, fallbacks and rollback
- [ ] **[2 PCs]** a second 0.7.12 client joins a 0.7.12 server: villagers, trades, mob movement work; no kick.
- [ ] **[old client]** 0.7.8 or vanilla 1.6.4 joins this server: not kicked; new blocks show as vanilla stand-ins (stonecutter = stone bricks, glass, observer = dispenser, workstations = cauldron/crafting table, barrel = chest, stained pane = glass pane), new items as the nearest vanilla item; Custom Art windows do not open for it; no crash.
- [ ] **[old client]** a Sonar block (only if you turn Sonar Block on to check) shows as a note block.
- [ ] **Rollback**: make a copy of a 0.7.12 world with a barrel of items, a stonecutter, a custom painting and a levelled villager; open it only in 0.7.12 or later: everything stays. Rolling back to 0.7.11 or older may crash or lose new items: that is the old build, not this one.
- [ ] A world saved by 0.7.12 opened in 0.7.11 or older may regenerate chunks (zstd region files); keep the backup. `MC_CHUNK_CODEC=zlib` before saving keeps a world older builds can read.
- [ ] If a build ever shows an "unknown" block, it is a dark grey cube with a magenta ?, unbreakable, and it comes back when the newer build returns.

## 11. Settings, launcher, install
- [ ] Launcher shows the Villagers and Structures pages and every new row with a tooltip; Render Dist. above 32 only when Extended View Distance is on.
- [ ] Options > Gameplay and World Rules pages are not cut off; hover each new row for a hint.
- [ ] Update from an old install offers 0.7.12 and keeps your settings. Stats per World [now on]: a second world has its own statistics.
- [ ] Save and Quit returns to the menu in a few seconds; no hang.
- [ ] Voice chat (if you use it): the mic opens without freezing the game, push-to-talk works.

## 12. How to report
- Crash or odd freeze: press **F3 + R** right after a glitch (flight recorder: `<game dir>/flight-recorder/flight-<date>.txt` plus a picture); a panic or crash writes its own `-panic.txt` / `-crash.txt`.
- Take a screenshot (F2) of anything that looks wrong and note the F3 coordinates.
- One line per finding, in `docs/playtest/RESULTS-0.7.12.md` or in chat: `section.item - what I did - expected - saw - repeatable? - screenshot / flight file`.
- Perf: "PC / render distance / old fps / new fps / tick ms / memory".
- Balance feelings ("L5 too slow", "guards too strong") are welcome: name the number you would change.
