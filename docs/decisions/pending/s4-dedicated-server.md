## D-pending: S4 dedicated-server semantics (spawn protection, every server.properties key, list files, the socket login)

**What.** `mc_serve` honours every `server.properties` key the 1.6.4 dedicated server reads, keeps its list files as the original does and
logs clients in over a socket as `ListenThread` / `ServerLoginNetworkHandler` / `RemoteConnection` do. Oracle: the original dedicated server in
process (`players N <scenario>` suites) plus, for the login, a Java socket bot (`LoginBot`) against its real listener whose actions and
answers are replayed against `netio::Listener` (`oracle_loginnet`). Keys the 1.6.4 jar does not read (`announce-player-achievements`) are not read.

| key | vanilla effect | port | test |
|---|---|---|---|
| spawn-protection | `isSpawnProtected`: overworld, ops list not empty, not an op, radius > 0, Chebyshev <= radius; dig start, block use, bucket / bottle / lily pad / spawn egg (`canModify`) | `interact.rs`, `World::spawn_prot` | oracle_spawnprot (r = 3, 0) |
| allow-nether | only the overworld ticks, `inPortal` stays set | `portal_step`, `Server::tick` | oracle_nonether |
| spawn-npcs | `tickEntity` removes villagers | `World::spawn_npcs` | oracle_nonpc (+ control) |
| texture-pack | `MC|TPack` after the 2nd world time at login | `Net::on_login` | oracle_s4keys::texture_pack |
| force-gamemode | a returning player's saved mode becomes the `gamemode` property's | `login_at` | oracle_s4keys (+ control) |
| player-idle-timeout | kick "You have been idle for too long!" past `t*1000*60` (int overflow kept); `lastActionTime` set by 11 handlers, not by moves | `touch`, `server_player_tick` | idle, idle2 (40000) |
| max-build-height | `getWorldHeight()` in hand action / use; "build.tooHigh" with the height | `Net::world_height` | buildlimit 128, 100 -> 96 |
| hardcore | new world: flag, difficulty 3; death = ban "Death in Hardcore" + kick | `HostConfig::hardcore` | hardcore (+ ban file), s4_startup |
| gamemode | `-1` NOT_SET stays NOT_SET; 1, 2 | already general | gmnotset, gm1, gm2 |
| allow-flight | past 80 floating ticks "Flying is not enabled on this server" | existing | flykick, flykick1 |
| max-players, white-list, op-permission-level, view-distance | login "The server is full!" (before the duplicate check), list files, ping count; view radius 3 and 7 | `can_login` | loginnet (max 3), listload, lists, view3, view7 |
| online-mode | **refused when true** (hard rule 4) | `mc_serve` | s4_startup |
| enable-query / enable-rcon / snooper-enabled | listeners / usage report | accepted, a note is printed, no listener | s4_startup |
| level-type=FLAT, enable-command-block | superflat generator / command blocks | still refused (S6 owns the second) | s4_startup |

**Bugs the oracle found in the port** (all fixed): spawn protection ignored; `/whitelist add Alice` was lower-cased (vanilla keeps `Alice`, so
alice never matches it); a blank line in `ops.txt` is an operator named "" (protection turns on); ops / white list saved sorted (vanilla: `HashSet`
order); the ban list is a `LinkedHashMap` (insertion order, not hash order), its file has dates / expiry / header, messages carry the expiry
("yyyy-MM-dd 'at' HH:mm:ss z"); `a§z` is a legal name (the regex strips `§[0-9a-fk-or]` only); every reader exception (bad id, string too long, bad
RSA block, 17-char name) closes the socket with NO packet; a status before the handshake and an undecryptable nonce give "Internal server error";
packet 204 in the login is "Protocol error", 1 / 108 / 250 are ignored; the full check comes before the duplicate check and a duplicate kicks the
OLD player ("You logged in from another location"); a closed connection lingers 2 s; a half ping is read after 1.5 s of silence; the login timeout
is 600 server ticks (the sockets are polled twice a tick); a client that sends nothing for 30 s is dropped; packets 1 / 2 / 252 / 254 in the game
kick ("Protocol error, unexpected packet"); the lily pad item (111) did nothing on water.

**Deviations (documented).** Dates in the ban files are UTC (the original writes the machine's zone); `texture-pack` bytes are UTF-8 (`getBytes()`
is the platform's); list files end lines with `\n`; a kicked player that stood in a tracker's watcher list keeps receiving that tracker's packets
in the original's *in-process* probe connection (a dead connection on a socket): the probe scenario avoids it (P1's respawn click comes before P2
joins). **Found, left:** `view-distance=15` (`worldview15` was captured and dropped): the login populates far more chunks and the entity ids diverge from the first
minecart-chest run on (id 3270; the original has items where the port has a mob) - a world-generation / population matter, not a server setting.
Not tested: spawn protection outside the overworld, the 1200-tick `disconnect.timeout`, IPv6 addresses in `canLogin`.

**Alternatives rejected.** Reading the keys but ignoring them (silent); refusing `online-mode=true` only with a warning (hard rule 4 asks for a
refusal); a mock of the original's client for the login (the bot is the original's own protocol, replayed).

**Done / open.** Done: every row above, all tests green (mc-server + mc-core 779 passed, CLIPPY OK). Mutants (tests/mutants/S4_*.py): spawnprot 12/14
killed, keys 15/15 (after strengthening: a Nether with 9 chunks and a lava source, a watcher at the build limit, the ban file), login 16/23.
Survivors, left: lily pad `isAir(y+1)` and `metadata == 0` (the ray only hits still water, so the second is equivalent; the first needs a ray that
crosses a block above the water); `portal_due(.., nether_allowed)` is redundant (portal_time never rises) ; login: an S2C-only packet id (C2S
whitelist), the 1.5 s partial-ping timer, the 600-tick count (the replay counts every poll), packets 1 / 108 / 250 ignored in the login, the
"Forever" case-insensitivity and 12 AM of the ban header, a lone CR in `read_lines`. Open: enable-query / enable-rcon listeners (QueryResponseHandler,
RconServer / RconClient; the oracle needs runtime ports), snooper (never), FLAT, enable-command-block (S6), the 1200-tick `disconnect.timeout`, IPv6
`canLogin`, spawn protection outside the overworld, `view-distance=15` population.
