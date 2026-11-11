# ATM-1 decisions (biome atmosphere: format + simulation core), 2026-11-10

Beyond `docs/extensions/studio/BIOME-ATMOSPHERE-PLAN.md` (sections 2, 3, 7); all in `crates/mc-content/src/atmos/`.

- **No COMPAT bump, pack format stays 2.** The new entries (`particles/`, `atmosphere/`, `textures/particle/`) are unknown sections to an
  older reader: kept with a warning, never refused. The sync (`MCRS|Content`) carries the `.mcsp` bytes unchanged.
- **A wrong entry does not refuse the pack** (as entities): the pack reads, the entry is left out and named in `ContentPack::warnings`
  ("particles/typo.json: not an emitter file: unknown field `rat` ..."). Only structural faults refuse (not JSON, not an object, a PNG that is no
  strip, size limits). Writers (`atmos::pack_entries`, `Preset::pack_entries`) validate first and return the error.
- **Unknown JSON fields are errors** (`deny_unknown_fields`): within format 1 an unknown key is a typo; a newer `format` is refused by number.
- **One profile per biome id; the later one wins** (later profile, later pack), with a problem line. So the blend weights sum to 1 (profiles +
  "none"). A biome in two profiles is not a mix of both.
- **Profile attaches by name; names are resolved by the caller**: `AtmosSet::resolve_biomes(lookup)` (name as written; `normalize_biome_name`
  = lower case, spaces as `_`). Unknown name = problem, not error. Regions are expanded to biome names by the Studio (ATM-5), not stored.
- **`replaces_void_dust`** (profile flag) is decision 6: `AtmosSet::replaces_void_dust(biome_id)`; ATM-2 must skip `depthsuspend` in the cells
  of such a biome. Without a pack nothing is asked.
- **Blend**: target = share of a 5 x 5 grid of 4-block cells (at the camera's y), at most 2 profiles (the others fold into "none"; ties go to the
  lower index); the weights in use ease 1/20 per tick, so a transition can hold a third (leaving) profile for one second.
- **Emitter files belong to their pack**: a profile lists emitters by name from the same pack. Keys in a world are `pack_id:name`.
- **Sim details the plan left open**: `air` area = a cube (not a sphere) of `radius`; positions are f64, everything else f32; 4 tries per spawn
  to find a valid cell; spawns are round-robin over the active emitters so a small per-tick cap does not starve later ones; the CPU guard is a
  pure function (`CpuGuard::observe(ms)`), the caller times the tick; particles beyond 80 blocks of the camera end; `collide: die` also ends
  a particle whose cell is unloaded.
- **Time of day**: day 0..12000, dusk 12000..13800, night 13800..22200, dawn 22200..24000 (`dusk_dawn` = dusk or dawn).
- **Presets use `vanilla:0` only** (no PNG in the repo). "Falling leaves" therefore draws foliage-tinted dots until a leaf strip is added
  in the Studio; "Deep dust" copies the aura's size, grey, lifetime (20..100) and tiny random drift.
- **Setting default (coordinator, 2026-11-10): all graphics features are OFF by default.** ATM-1 adds no registry row. When ATM-2 adds
  `biome_atmosphere` (and ATM-3 `atmos_fog`) the default is **off**, not the "on" of plan decisions 1 and 4; `atmos_particles` quality follows
  (Off until switched on). Without a pack nothing changes in any case.
- **Not done here** (later slices): rendering and atlas (ATM-2), fog application and tint math (ATM-3), the closed-form optical depth CPU
  mirror (ATM-4), Studio UI (ATM-5), the GPU-based default of `atmos_particles` (ATM-2, decision 4), settings rows.
