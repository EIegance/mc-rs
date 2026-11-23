# WORLDGEN-FIX-A (audit 1122 findings 1 and 2)

## 1. Stamps for the client's seed LOD
- Wire: `MCRS|Gen` message gets a stamp section (`[u32 len][bytes]*`, then u32 section length, `STP1`) between the deflated config and the `WID1` world id.
  Older clients read the zlib stream and ignore everything after it (test with a plain zlib reader); an older server sends none. Stamps are limited to 6 MB per
  message (`MAX_WIRE_STAMPS`), the rest stay missing (the client then builds nothing from the seed instead of wrong terrain).
- Client: `Sampler::new` returns `None` while any stamp the config names (`stamps::referenced`) is not in the library; `LodClient::apply_seed` does not start the
  source (keeps `seed_info`, retries every call, logs once) until `SeedInfo::missing_stamps()` is empty. So sections are never made short, and a pack stamp arriving
  late (MCRS|Content) simply starts the source then. No "regenerate when one arrives" is needed because nothing is stored before.
- Section stamp: +4 on the sampler version part of `SeedInfo::stamp()` when the config has stamps, so sections an older build made of such a world without them (same
  stamp before) are stale and replaced. Worlds without stamps: stamp unchanged.
- Decision: stamps travel inside the Gen message, not a new fetch channel (simplest, same fragments/serial/assembler). A stamp the server itself does not have is
  not sent; the server's generator drops it too, so the client also builds nothing (documented limit).
- COMPAT 47 -> 48 (changed channel payload). Old clients keep working (they ignore the section); no gating needed.
- `stamps::forget` (library removal) exists for tests; `mc_core::worldgen_ext::stamps` re-export and `lod_seed::stamped_world_for_tests` are test support the
  client's test uses (the client crate has no direct mc-worldgen-config dependency).

## 2. `get_surface_height` in tall worlds
- Scan now starts at `highest_offset_all() + 15` (high bands too). Vanilla-height worlds: `highest_offset_all()` equals `highest_section_offset()` (no band
  extension on the chunk), so the scan is the old one. Callers (spawn fuzz, animals, sand/clay/gravel patches, villages, temples, End return) all want the real
  surface and get it. `HEIGHT_SITES.md` is generated (`height_audit.py`) and was not edited by hand.
