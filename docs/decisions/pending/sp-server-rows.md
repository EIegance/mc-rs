# SP-SERVER-ROWS: single-player switches for the dedicated-server rows (user 2026-11-07)

User: "Yes add switches in single player, just with any addition". Every row that was dedicated-only (`Side::Dedicated`) and changes
gameplay or server performance is now an `Integrated` row: a client key in `rust-extensions.txt` (snake_case), the server key of
`server.properties` unchanged (hyphens), the same default, Apply = NextWorld (read when the world opens). Path: the registry row,
then `ExtOptions` (`ext_options.rs`, KEYS), then `integrated_start::with_server_rules` over `HostConfig::integrated`, then
`Host::open_integrated` sets the three dimensions (the same `set_*` calls as the dedicated server). Same path as `snow_golem_damage`.

## Given a single-player row (19)
| Server key | SP key | Page | Game page / category |
|---|---|---|---|
| dormant-mobs | dormant_mobs | Mobs | World / Simulation |
| crowd-push-cap | crowd_push_cap | Mobs | World / Simulation |
| deep-hunt | deep_hunt | Mobs | Gameplay / Mobs |
| deep-no-portals | deep_no_portals | Mobs | Gameplay / Mobs |
| enderman-griefing | enderman_griefing | Mobs | Gameplay / Mobs |
| monster-spawn-max-light | monster_spawn_max_light | Mobs | Gameplay / Mobs |
| mob-cap-monsters, -split-monsters, -monsters-surface, -monsters-underground, -animals, -ambient, -water | mob_cap_* | Mob Caps | World / Simulation |
| deep-mob-cap, mob-cap-deep-monsters, -animals, -ambient, -water | deep_mob_cap, mob_cap_deep_* | Mob Caps | World / Simulation |
| server-relight | server_relight | World Rules | World / Rules |

Already had a single-player row before: snow-golem-damage, chunk-send-rate, simulation-distance, view-distance, mob-difficulty,
breakable-bedrock, enchanting-rework, illumination-enchant, worldgen, content-packs, ca-enabled, all `bp-*`, announce-achievements,
stats-survival-only, fix-traveller-position, spectator-mode, modern-commands, modern-trapdoors.

## Kept server only
| Key | Reason |
|---|---|
| extended-view-distance | Single-player already goes to 32 chunks with the Vulkan Render Distance (VK-RD); the row is the dedicated server's opt-in. |
| max-lod-render-distance | Single-player has Far Chunks (`far_chunks`, Performance) and Distant Terrain; this is the dedicated server's far-ring length. |
| share-skins | Relays skins between players; there is no one to relay to. |
| serve-client-updates | Update service of a public server. |
| voice-enabled, voice-port, voice-range, voice-shout-range, voice-max-bitrate, voice-groups, voice-group-cross-dimension | The voice server (UDP port, ranges, groups for several players); single-player has one player. |
| ca-uploads, ca-quota-mb, ca-rate-kbps | Who may upload, space per player and download speed: shared-server protection. |
| ca-max-px, ca-max-disc-secs | Size limits that protect a shared server; single-player always has the maximum (64 px, 360 s), which no one needs to lower. |
| worldgen-preset, worldgen-height | A new single-player world picks its preset on Create World, and an old one is upgraded from the world's Edit screen. |
| Vanilla properties (port, ip, max-players, white-list, motd, online-mode, pvp, spawn-npcs, allow-nether, allow-flight, ...) | Not extensions; network or world properties single-player has no use for or sets in its own screens. |

## Decisions
- Labels, hints and defaults are the dedicated rows' (only the enderman hint says "on is vanilla"); "Deep Water Mob Cap" became "Deep Water Cap" so
  it fits a 150 px button with "1000".
- New pages: `Mobs` (top level, 6 rows) with the child `Mob Caps` (12 rows); Gameplay is full (12 controls and navs). The Server Manager still
  shows all of them in its Mobs category (`server-relight` stays in its Server category, `monster-spawn-max-light` in Mobs).
- Apply: Restart on the server rows became NextWorld on the single-player ones (a world opens a new integrated server).
- Defaults on in single-player mean a world opens with deep-hunt, deep-no-portals, dormant-mobs and crowd-push-cap on, as the dedicated server;
  the user can switch each off. The Deep rules act only in a world with a Deep (tall world).
- No `COMPAT` bump: no packet, id or world format changed.
- Rule for new server extensions: give the row a single-player key at once (`.integrated(..)`, an `ExtOptions` field, one line in `with_server_rules`).
- `bp-witch-spawn` (Backports > Fixes, default on; branch worktree-agent-ab8f7ef3bbcc24f9d) was not on main when this branch was cut: not audited here. A Backports row is a launcher-only `bp()` switch with `.integrated("bp-...")`, so it already reaches single-player through `crate::backport::current()`; the coordinator checks the row has `.integrated` and a `mc_backports` feature when it lands.
