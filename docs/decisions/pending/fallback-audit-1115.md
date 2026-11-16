# Fallbacks audit 1115: decisions

- #3: `client_level` takes a 4th argument (registered `MCRS|Vox`); `Ext` without `Vox` is level 0. Players get `fb_vox`.
- #4: a creative 107 that clears a slot holding a stand-in-able stack remembers the real stack (at most 8, `fb_creative_cleared`); a later 107 whose stack equals the
  stand-in (id, damage, count) puts the real one back. A stand-in picked from the creative tabs with nothing cleared stays the plain vanilla item.
- #5: placeholder item ids are accepted for slot moves (not for throws).
- #8: kept raw only for a newer `V` or an unknown profession (SPEC 5 literal), not for any unreadable record.
- #9: on a level rise the server also re-tracks the player's tracked entities (remove + spawn again) and re-sends the band sections the client holds.
- #10: not fixed in code: LOD voxel states are not substituted; SPEC section 4 now says so (a hole in the far terrain, no crash).
- #11: `chunk_has_foreign` is level-aware (the id's row applies at that level); the far worker flags chunks with any id > 173 and the others skip `substitute` (`fb_skip`).
