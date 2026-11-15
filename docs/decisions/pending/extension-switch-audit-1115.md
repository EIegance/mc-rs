# Extension switch audit 1115 (fixes)

Source: `U:/mcwt/reports/extension-switch-audit-1115.md` (7 findings).

- 1 `sonar-block`: a server.properties without the key is OFF (registry default, user 2026-11-13); test flipped.
- 2/3 Sonar + Illumination: `MCRS|Ext` flag bits 2 (sonar) and 3 (illumination), same VERSION 1/2 payloads, so older peers ignore them
  and nobody is kicked. The server announces the process switches (`sonar::active`, `illum::active`: set by `mc_serve` or by the
  single-player world's open). The client clears both on a network join and sets them from the bits. The helmet cones now also need
  `illum::active()`, so they follow the world's switch (NextWorld), not the client row mid-world.
- 4 `craft_shift_into_inv_grid` gets `.needs("craft_shift_into_grid")` (greyed, "Needs Shift-Click to Grid on.").
- 5 `craft_shift_into_grid` relabelled NextWorld (the integrated server has no live re-apply path; building one for one row was not worth it).
- 6 `render_distance` stays Live (the draw distance is live); its tooltip now says the SP world sends that many chunks from the next world on.
- 7 `chunk_prep_thread` relabelled Live (read per bulk packet). NOT changed, on purpose: `fill_order` is read once in `start_fill_gate`
  at world open (the audit was wrong, NextWorld is right); `ca-*` apply only after the `art reload` command on a dedicated server, so
  Restart stays the honest label.
