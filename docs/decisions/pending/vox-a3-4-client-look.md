# VOX A3-4 client look (decisions)

- Title kind 2 "enter" is gated by a feature channel `MCRS|Vox.Enter` (14 chars) that the new client lists in its REGISTER next to `MCRS|Vox`; a server sends
  kind 2 only to a client that listed it (an old client would have read kind 2 as a tier-up). Wire format unchanged (VERSION 1, same Title body). `COMPAT` 33 -> 34.
- Enter text: "Oakham - Town"; unnamed: "Unnamed village - Hamlet". Shown on entering (outside -> inside, or village -> village), per player and village at most once per
  6000 ticks; the check runs every 20 ticks, overworld only, and needs the overhaul and `village_life` on (the tier is only kept with it).
- "Inside a village" = horizontal distance to the record's centre <= max(radius + 16, 32), nearest centre wins (not the Ledger reach of 96, so a village without a Ledger counts).
- Sleep: `vox_show::is_sleeping` = sleeping flag (metadata 17) or activity SLEEP (18); a guard (humanoid) with activity SLEEP lies flat too. The pose is
  pitch -90 about x (face up) with lift 0.3 and 0.9 back along the body; not checked on screen (no local build). If the head lies the wrong way round in a bed, flip
  `LIE_FLAT.pitch` / `along` in `vox_show.rs`.
- Fisherman sound `random.splash` volume 0.08, pitch 1.2, once per 100 ticks; Consul uses `enchantmenttable` while in the WORK activity.
