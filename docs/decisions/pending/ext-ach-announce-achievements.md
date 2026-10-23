## D-pending: EXT-ACH: announce a first achievement in chat (`announce-achievements`)

What: an extension (not vanilla, default off). When a player earns an achievement for the first time on a server (`mc_serve`, the
integrated server), every player gets one chat line `<player> has just earned the achievement [X]`, X in green (modern Minecraft's
wording). Options: `announce-achievements` in server.properties (server manager Extensions tab, next to `share-skins`) and
`announce_achievements` in the Rust client's extensions file (Single-Player World group, in game and in the launcher, read when a
world opens). Off: no record, no file, no line; the packets are vanilla's.

Why: the user asked for modern-style achievement announcements. The line must be plain chat so vanilla 1.6.4 clients see it.

Facts found in the reference (not guesses):
- `ServerPlayerEntity.incrementStat` only sends `StatPacket` (non-local stats); the server keeps no record. The client's
  `PlayerStats.hasAchievement` decides the toast. So the server needs its own record for "first time".
- The `openInventory` achievement (stat 5242880) is `local`: never sent to the server. It is not announced (no way to know it server-side).
- The 1.6.4 lang has `achievement.<name>` keys but no `chat.type.achievement`. A translate root would print the raw key on a
  vanilla client, so the line is literal text siblings: `{"text":["<name> has just earned the achievement ",{"color":"green",
  "text":["[",{"translate":"achievement.mineWood"},"]"]}]}`.
- The port's 1.6.4 reader (`crates/client/src/net_client/text.rs`) reads `text` (string or array of strings and objects), `translate`
  with `using`, color, bold, italic, underlined, obfuscated. It has no `extra` and no `hoverEvent`. So no hover text: the spec allows
  one only if the format does; it does not, as far as the port reads it.

Alternatives considered:
- A `chat.type.achievement` lang key: not in 1.6.4's lang; would need a resource change. Rejected.
- Per-session memory only: a restart would announce again. Rejected: the client's record survives restarts, so the server's does too.
- system: true vs false: death messages use true (shown in commands-only chat). The line uses true.

Evidence: `crates/mc-server/tests/achievement_announce.rs` (off: stat packet only, no line; on: one line per player, first earn only;
other achievement once more; non-achievement never; record survives a restart). Unit tests in `achievement_ext.rs` (exact JSON; record
round trip). The JSON reading of the vanilla client was not run in the jar (the reference jars were not readable from this worktree);
the check is the port's reader above. Open: confirm on the original client that the line shows and has no hover.
