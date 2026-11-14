# Stress suite (tools/scripts/stress.py), decisions of the builder

- Scenario worlds are built by the server's perf probe on a VM (new phases `clocks`, `tntbuild`, flags `--hoppers N`, `--fuse N`, `--open`)
  and fetched with `remote.py perf --world-out`; they are region files only, so stress.py copies the bench world's level.dat into them
  (all seeded 4242; the probe's spawn is a few blocks off the bench level.dat's, the cameras use the probe's).
- Jungle: the 4242 spawn area is natural jungle, so the "dense jungle/forest" scenario is that terrain plus 576 planted oaks (probe `forest`).
- Mob farm (client): 420 creepers in an open 21 x 21 pen (persistent, no daylight burning) plus 20 hopper chains, on Normal difficulty
  (the bench options.txt is Peaceful, which removed the hostile mobs). Server farm scenario: the same count in the sealed `hall` (zombies,
  skeletons, creepers) plus hoppers; unchanged server behaviour (`--open` is the only place mobs are made persistent).
- TNT: the probe leaves one primed TNT with fuse 500 in the saved world; the chain goes off about 460 ticks after the world loads (window
  starts at path tick 380 and lasts 700). Redstone: 48 clocks, 96 (sticky) pistons below two ring corners each.
- Server 7 = the `busy` phase after `fly crowd` (8 players logged in), plus `crowd` as its own row (srv-crowd8); 8 = `hall` + hoppers.
- native RD 80 (user 2026-11-13): scenario `native80` exists, is skipped when the client's render-distance slider (registry.rs of the measured
  commit) stops below 80; it is a flyover on the bench world, so the ring beyond RD 32 is generated while flying.
- 1 % low = average fps of the slowest 1 % of frames; render-thread CPU = `#rt_frame_us`; GPU = `#gpu_us` (MC_GPU_TIMER).
- Baseline: client measured on the user's PC (RTX 4060 Ti) with 1-2 other agents' clients sharing the GPU part of the time (the table notes it);
  the fps numbers are 600-1000, so compare A/B in one run (`--compare REV`) rather than against old history rows.
- The cross-built client of the baseline (dbe0dc50f) and the worlds are cached in D:/mc-offload/scratch/stress (default MC_STRESS_DIR).
