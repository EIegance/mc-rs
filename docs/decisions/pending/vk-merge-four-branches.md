## D-pending: Integration merge of VK6, VK9, VK12 and VK-A onto main

What: the four Vulkan-track branches merged in order (VK6 emulator core, VK9 native terrain, VK12 native particles, VK-A
allocation audit). Five conflicts needed a choice; the rest auto-merged.

Choices:
- `render-vk/src/frame.rs`: both hooks kept. `FrameClient` (VK6 emulator, `client`/`serial`) and `WorldPass`
  (VK9 terrain, `world_pass`/`clear_override`). `end_frame` runs the client path or the plain submit, then
  `world_pass.end_frame()` for both. `begin_frame` already called `world_pass.begin_frame` on merge.
- Client path (`submit_client`) does NOT call the world pass's `record_transfers` / `record_draws`: VK9's doc
  says the emulator takes those calls as its hook, and the emulator is not wired to them yet. Terrain therefore
  does not draw while a FrameClient is installed. No client crate code installs one (grep: none).
- `MC_VK_CLEAR` (`clear_override`) applies to the plain submit only; the emulator path clears through glClear.
- `client/src/game.rs` `tick_block_atlas` keeps main's `animated_textures` gate and now also calls
  `renderer.atlas_sprites_changed` (VK9's notification) before the `set_block_frame` loop.
- `client/src/debug_info.rs`: VK-A's module kept (new `java_fixed`, the digit-vector version as
  `java_fixed_reference` in tests); main's `counter_text` import and fps test kept in the same tests module.
- `entity_render.rs` (VK-A borrow instead of clone) keeps VK-D's `name_tags()` gate; `sky_render.rs` uses the
  pooled tesselator and keeps VK-D's Details toggles.
- `launcher/src/game.rs`: main's side on every block. VK6/VK9/VK12 launcher blobs are older revisions of lines
  main already has (client_relight, VK-P particles, fps limiter, Details).

Evidence: `cargo check` (render-vk, client, client+vulkan, launcher, render-gl) clean; Oracle VM
`-p client -p launcher -p render-vk -p render-gl --no-doc`: 2054 passed, 0 failed; with `--features client/vulkan`:
2136 passed, 0 failed; GCP clippy: CLIPPY OK.

Open: `particles/vk_sink.rs` `Queue::take` is dead code in the vulkan build (one warning, not failing clippy).
Alternatives not taken: calling the world pass from `submit_client` (would put the renderer in the emulator's
rendering scope, which the emulator owns).
