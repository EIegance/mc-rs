# ART-MANAGE M1 decisions (not settled by MANAGE-PLAN.md)

- **Ops and the global cap**: `ca-ops-unlimited` lifts the per-player limits only; `ca-total-mb` (2048 MB) applies to everybody, operators too (it protects the disk).
- **Cap counts live + pending bytes**, each file once; the trash does not count (it is purged after `ca-trash-days`).
- **No `ServerFull` code yet**: M1 changes no packet, so a refused per-player limit and a refused global cap both answer `Quota`. M2 adds code 10.
- **Hello quota**: `quota_bytes` = painting limit + disc limit (u64::MAX if either is unlimited); `used_bytes` stays the player's total.
- **Re-upload of trashed bytes**: a file its owners deleted (removed_by = a player) comes back from the trash when anyone uploads the same bytes (charged, becomes co-owner). An operator's removal (`removed_by = #server`, and v1 removals, which have no removed_by) stays refused (`NotAllowed`) until purged.
- **Last owner deletes**: the row keeps that owner (they may restore it); a non-last owner is dropped from `owners`.
- **Purge**: purged row + blob are deleted (no tombstone); clients then get `Missing` instead of `Removed` (same fallback in M2). A v1 removal has no `removed_at` and never expires by age (only `art purge all|<hash>`). `ca-trash-days=0` purges at the next purge (open, hourly tick, `art purge`).
- **Purge schedule**: at open, every 72000 ticks, and `art purge`.
- **`ca-quota-mb`** is no longer a registry row; an explicit value in an old server.properties still feeds both MB keys when those are absent.
- **Settings rows apply `Restart`** (not Live) until M4 sends `art reload` from the Server Manager; `art reload` already works. No single-player switches: SP uses the defaults with everyone an operator, so with `ca-ops-unlimited` on (default) there are no per-player limits; the global cap and trash days still use the defaults.
- **Command level 3** (console, operators). Output lines start with `[art] ` and are `key=value` words (title last); `[art] saved` follows each change, also after a finished upload and an hourly purge.
- **players.json** keys are lower case names; `art ban` writes `uploads_off`. `art limit <p> <kind> default` drops the override; `unlimited` is accepted for count and MB.
- **Write check**: `easel_write` / `disc_lathe_write` answer `NotAllowed` for a hash the writer neither owns nor co-owns (operators excepted, also for an `ca-ops-unlimited=false` operator).
- **Fallback/timeout settings** (`ca-fetch-timeout`, `ca-fallback-*`) are M2.
