# coord-integ-1111b fixes (agent integfix)

- gpu_bench: the start / publish / retest items are used only by the Vulkan glue; `#![cfg_attr(not(feature = "vulkan"), allow(dead_code))]` on the module (the OpenGL-only clippy pass).
- session.lock: `check_token(world, 0)` is Ok (a host that never acquired owns no lock; hand-built test hosts use 0); `touch` of a deleted lock writes the owner's token.
- Side files of oversize chunks: deleted only after the region file without the stub is written (`Core::stale_side`); a re-created side file is dropped from that list.
- Spawner held-chunk cap is `view + 1` (ticking stays `view`).
- Client Deep items test: the client's copies are found by the server network ids (a surface item of the world is another entity).
- Flight recorder: packet 248 and Voice-screen keys are left out.
- Teleport to a Deep place without its sections arms the arrival hold (not only the first position packet).
- Not done: fsync only at the end of an autosave batch (needs a batch API; each write_atomic still syncs); dropping boat moves older than a refusal (no sequence number in `MCRS|Vehicle`; the boats work reworks it).
- Spawner set at a small view: radius `view + 1` (vanilla's inner `view` plus the edge ring, as the coordinator's review asked); a spawn pack that starts in the last inner chunk may walk into the edge ring and generate it, as in vanilla. The held-view test allows the ring and checks one past it. Ticking stays inside `view`.
- Hopper bowl hint shortened to one sentence (limit 125 chars).
