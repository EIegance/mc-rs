# downloads-audit-fixes (audit 1124: U:/mcwt/reports/downloads-audit-1124.md)

No wire change, no COMPAT bump. Update signing keys and the signature check untouched.

- M1: the 2 GB art store cap now counts the trash. At the end of an upload (final chunk) `ArtStore::make_room` purges the oldest trashed files until live + trash +
  the bytes of running checks + the new file fit; if the live files alone leave no room nothing is purged and the answer is `ServerFull`. Legacy removals without
  `removed_at` are purged last. `Begin` still checks only live bytes (a Begin spammer cannot purge other players' trash).
- S1: at most 3 upload checks run at once (`MAX_CHECKS`), the rest wait in line (no `Busy`: the finished upload is not lost); bytes of running checks are reserved
  against the cap, so parallel uploads cannot overshoot it.
- S2: `run_job` deletes every older `.mcu.part` before starting and the part of any bundle that fails (not for cancel / network errors: those resume).
- S3: client pack cache capped at 256 MiB (`CACHE_CAP_BYTES`), least recently used first, packs of the current offer kept. NOT done: rate limit of offers / the
  hashing of cached packs per offer (a legit live re-offer must not be dropped).
- S4: `.part` files count in the art cache cap; at most 256 pending wants (`MAX_WANTS`), later ones get the fallback (`Missing` event).
- S5: partial uploads may declare at most 128 MiB together (`MAX_PARTIAL_BYTES`), else `Busy`. Per-IP limit left as is (hardening only).
- S6: at most 4 `client-built-*` folders per server, least recently used trimmed when a new one opens.
- S7: a decoder panic in a record stream is caught; the window is marked done and the caller resets `pending`.
