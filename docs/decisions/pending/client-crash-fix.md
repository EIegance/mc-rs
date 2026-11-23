# client-crash-fix (audit 1121, P1 + P2)

- PNG caps: `render_gl::Image::decode_png` refuses a header with a side over 16384 or more than 8192 x 8192 pixels (the audit's
  "8192 x 8192 for textures / packs", with a longer side allowed for strips); checked on the IHDR before the buffer is made, usize math.
  `mc_art_image::decode_canonical` refuses a side over `MAX_CANONICAL_DIM` = 1024 (16 blocks x 64 px, the largest painting the Easel can make).
- Every caller already maps `Err` to a missing texture / default icon / skipped file; a pack-supplied `ascii.png` over the cap is still
  a `fatal(..)` message at start (font is vital), not an allocator abort. Not changed (a pack that breaks the font is a broken pack).
- A cached painting that fails `decode_canonical` is removed from the shared art cache (`custom_painting::on_ready`), so no other server
  that names the hash retries it.
- Swapchain: a rebuild failure that is not SURFACE_LOST / DEVICE_LOST / a fence-wait timeout skips the frame (`dirty` stays set) and is
  retried every 250 ms (`SURFACE_RETRY`), given up (old exit-and-save path) after 30 s of continuous failure (`SURFACE_GIVE_UP`).
  Tested through the pure `rebuild_outcome`; the real `rebuild()` cannot be made to fail without a GPU.
- No setting, no COMPAT bump (no format or packet change).
