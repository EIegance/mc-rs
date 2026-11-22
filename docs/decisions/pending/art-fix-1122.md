# ART-FIX-1122: three art findings of the voice + art audit 1122 (A1-A3)

Source: `U:/mcwt/reports/voice-art-audit-1122.md` (A1-A3). Voice code untouched.

## A1 decoded pictures held until disconnect (client, `custom_painting.rs`)
- A picture that is drawn (`front` / `texture_image`) is stamped with its last use. Every tick (`pump`) pictures nobody drew for 60 s
  (`PICTURE_IDLE`) leave memory and the rest is trimmed least-recently-drawn-first past 64 MB (`PICTURE_CACHE_BYTES`).
- The state becomes `Art::Cached`: still a picture on the wall (front and texture key unchanged), its file stays in the cache.
  When the renderer makes its texture again, `texture_image` decodes it from the cache file outside the lock; a file that
  is gone or damaged becomes `Gone` (fallback), the same as a bad download.
- Decision: scene pictures (visual scenes, no file) are never dropped. The cap and idle values are my choice (not in the
  spec); they can be changed in one place.

## A2 refused disk write leaves a painting blank / disc silent (mc-net, `art_client.rs`)
- An append that fails no longer removes the want. The download is marked timed out (`TimedOut` event: the fallback shows,
  same as a slow download) and asked again from the held length after `retry_backoff(n)`: 10 s, 20 s, 40 s, 80 s, 160 s, 300 s
  at most. A successful write resets the count. Only the timeout branch of `check_timeouts` retries it, and that branch
  now also runs when the server's fetch timeout is 0 (it used to return early; the never-timeout test still passes).

## A3 temp files of an interrupted write stay in the cache (mc-net)
- `ArtCache::sweep()` (= evict with no keep) removes `<hash>.tmp` files older than 1 hour, and runs when a connection starts
  (`net_client`). The 1 hour guard keeps another game instance's write in progress.
  Decision: "on start" means start of each connection, so a crash leftover goes at the first start after it is an hour old.

Tests: `a_refused_disk_write_shows_the_fallback_and_is_retried_with_a_growing_wait` (A2),
`leftover_temporary_files_of_an_interrupted_write_are_deleted_on_start` (A3),
`a_picture_nobody_draws_for_a_while_leaves_memory_and_is_decoded_again_when_drawn` (A1).
