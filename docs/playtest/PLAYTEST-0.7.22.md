# Playtest 0.7.22

New since 0.7.21. COMPAT 55: a 0.7.21 client can still join a 0.7.22 server (no kick); it just lacks the newest fixes and the new LOD format. Most of this build is fixes found by audits plus your 0.7.21 LOD notes.

## Your 0.7.21 LOD notes
- [ ] **No holes:** fly fast over new land (cold cache). No black caves / sky / lava holes and no floating pieces: missing pieces show solid side walls, and a coarser piece stands in until the detailed one is ready.
- [ ] **Load order:** the nearest LOD fills first, ring by ring outward; the horizon is never empty.
- [ ] **No dithering on first appearance:** new chunks and LOD pieces just appear. The only dither left is the short crossfade when terrain already on screen changes detail (Level Blend slider; 0 % = hard swap). The old "Fade In" setting is gone.
- [ ] **Stand-ins near you:** in the first seconds, nearby stand-ins are at most a little coarser and flat-coloured (no giant tiled blocks).
- [ ] **Nearby lighting:** near LOD chunks have correct light and shading (no odd dark/bright patches).
- [ ] **Grass sides:** LOD grass block sides show the biome-tinted grass fringe like real grass.
- [ ] **Tall grass:** real tall grass/flowers continue about 160 blocks past the real chunks; the grass edge should be far away and not pop.
- [ ] **Snow:** distant snow layers shimmer less (nearer snow may still flicker a little - more to come).
- [ ] **Water:** no off-colour line where real water meets LOD water. Watch for chunk-sized pale water patches in lakes that span two biomes (not reproduced yet - report with a screenshot if seen).
- [ ] **Black seam lines** along chunk edges: still not reproduced - report with a screenshot if seen.

## HDR (alpha, off by default)
- [ ] Windows HDR on, then Graphics > Shine > HDR (restart). Glowstone, lava, torches, fire, the sun, lightning and the end portal should be really bright; everything else as before. Paper White and Max Brightness sliders apply live. Checklist: docs/extensions/hdr/PLAN.md.
- [ ] HDR off: the picture is exactly as before.

## Bandit villages
- [ ] Now about 1 village in 40 (new villages only), and bandits chase at about villager running speed instead of very fast.

## LOD (more)
- [ ] **Smooth light on the near LOD:** with Smooth Lighting on, the closest LOD shades like real terrain at the edges (darker corners, soft steps). With it off, it looks like 0.7.21.
- [ ] **Speed:** with the LOD on, frames should be a little lighter (about 6-8 % less GPU time in the tests). Nothing should look different.
- [ ] **Fence rails:** fences, walls and nether fences in the near LOD show their rails, not just posts.
- [ ] **Zooming:** zoom in, zoom out, zoom in again at the same place: the second time it should be sharp almost at once (about 0.2-0.5 s instead of 1-1.5 s).
- [ ] **Distant Fog setting:** Far (default, same look as before), Scaled (fog starts closer, like vanilla) and Off (no fog) now each do something.
- [ ] **After a respawn on a server:** distant terrain keeps filling in (it could stop for good before).

## Villagers
- [ ] **Hurt villagers rest and heal:** a villager below half health goes to its bed during work hours and is at full health by the next morning, then goes back to work. No healing while fleeing a raid.
- [ ] **Muster:** during an alarm, guards gather on the outer seats around the village heart, not under the bell; when the seats are full they use spots nearby.
- [ ] **No double-booked spots:** two villagers never stand on the same queue spot.
- [ ] **Cleric minions:** a minion that walks into a nether or end portal vanishes (it used to become a real, permanent mob). The summon cooldown survives a reload.
- [ ] **Creepers:** a bow guard out of arrows backs off from a creeper instead of drawing the sword.

## Physics ragdoll
- [ ] **Long falls:** ragdoll during a long fall onto a thin floor - the body lands on the floor, never through it or through walls.
- [ ] **Idle kick:** on a server with an idle timeout, being kicked while limp no longer crashes the server.
- [ ] **Smaller fixes:** no suffocating in low ceilings, quitting while limp saves you correctly, knock-back / pushing / water entry behave, spectators don't bump bodies.

## Saves and data safety
- [ ] **Nothing to see in normal play.** If a world's level.dat or a player file can't be read (antivirus, backup tool), the game now refuses with a message instead of making a new world / a fresh player and overwriting the real one.
- [ ] **Stop / Ctrl+C / close always saves**, even with saving switched off.
- [ ] **Server Manager backup:** saving is switched back on even if a backup fails half-way.

## World Studio
- [ ] **Edit while publishing:** keep editing while a live publish or "Apply to world" runs - your later edits stay unsaved (and the close warning appears) until the next publish.
- [ ] **Crash draft:** after a crash, Studio offers your draft; restoring it and publishing only replaces what the draft contains, never wipes other structures/entities/spawns/atmosphere.
- [ ] **Loot simulator:** stops after a moment and says how many rolls it did instead of freezing.

## Servers, voice, Manager, installer
- [ ] **Voice group password:** wrong tries are counted per IP (reconnecting or a new name doesn't reset them) and lock out for longer each time.
- [ ] **Server Manager "Clear old updates":** after a rollback, the build you rolled back to is kept.
- [ ] **Art uploads:** deleted paintings/discs now count toward the server's art space (no more filling the disk by upload-delete-upload).
- [ ] **Installer:** uninstall (keeping data), then reinstall into the same folder - your worlds are still there. Importing an old portable install with a same-named world imports it as "(imported)" instead of merging.
- [ ] **Launcher:** closing the launcher while playing no longer crashes the game.
- [ ] **Light shafts** are unchanged (still the old version, off by default) - HDR came first.

## Settings
- [ ] **Duplicates gone:** potion and block-break particles are just their sliders (0 % = off); our Clouds row is gone (use vanilla's Clouds); Max FPS "Unlimited" plus a vsync switch replace "Uncapped FPS". Your old values carry over.
- [ ] **Sonar block** setting is hidden until the block does something.
- [ ] **LAN voice** uses your voice settings when you open a world to LAN.

## Backports
- [ ] **Boats:** a boat you steer presses wooden pressure plates, trips tripwires and takes cactus/fire damage.
- [ ] **Buttons** on floors/ceilings look and target right; **jukebox** keeps playing (and its redstone signal) after a restart.

## World generation
- [ ] **Blend seams:** no new cliffs at biome/preset borders when exploring while the world autosaves.
- [ ] **Strongholds:** an eye of ender always leads to a stronghold that exists (not into a Beta Lands region or a spot where none was built).
