## D-pending: C10 - HUD command stream cache (`hud_cache`, default on, Live, Optimisations)

Where: `crates/render-vk/src/emu/thread.rs` (capture / replay of queue entries), `emu/mod.rs` (`stream_*`), `crates/client/src/hud_cache.rs`
(keys, the cache), `game.rs` `render_hud` (three segments). Setting: ext key `hud_cache`, env `MC_HUD_CACHE`, registry row on the
Optimisations page. Check mode: `MC_HUD_CACHE_CHECK=1` (re-record on an equal key and compare, live commands are drawn), `=script` (also drives
the inputs through a fixed script: damage, eating, XP, slot switching, pops, a glint stack).

Decisions (not settled by the roadmap text):
- The cache works one level below the GL calls: it records the emulator thread's queue entries and queues the same words again. It therefore
  needs the Vulkan renderer with `emu_thread` on (the default); with the GL renderer, `emu_thread` off, or no worker every segment is drawn live.
- Three segments: (0) hotbar frame, crosshair, boss bar, status bars; (1) the hotbar items; (2) experience bar / level / jump bar. The sleep
  fade, held-item name, overlay message, sidebar, chat, player list, F3 and the vignette / pumpkin / portal overlays stay live (vignette depends on
  the brightness of the block the camera is in, the portal on the partial tick; they are cheap or rare).
- A hotbar with an enchantment glint is never cached (segment 1 only): the glint reads the clock every frame. Other segments still are.
- A recording is dropped (the segment runs live and records again) whenever it held a sync point, a texture or display list made, freed or
  uploaded, or a closure that owns memory. A texture / list made or freed anywhere ends all recordings (`Emu::res_gen`); a resource reload,
  language or font switch does too (`hud_cache::invalidate`); any option change does (`gfx_options::epoch`).
- Check mode compares the queue words; while a recording is open the queue zeroes an entry's room before writing it, so the padding of a closure is
  the same in two recordings (without it the first runs showed padding-only differences at entry 1 of every segment). Evidence: every HUD scene (35) and the script mode (8 seeds x 3 scenes) give 0 different;
  taking `food` out of the key on purpose is caught in 3 of 3 seeds. Screenshots with the cache off and on are byte-identical.
- What the numbers say: the cacheable part of the HUD is about 13 us of main-thread CPU per frame on this PC (`gui` 0.016 -> 0.003 ms in a full survival HUD);
  the flight world has an empty HUD (0.003 ms either way). The 0.19 ms of the user records is wall clock and mostly not this part.
- No `COMPAT` bump: no packet, block, item or world format changed.
