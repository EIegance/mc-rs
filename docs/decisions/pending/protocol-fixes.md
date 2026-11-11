# Protocol / COMPAT audit fixes (2026-11-11, branch worktree-agent-a21e7772015aba5b7)

Follows `protocol-audit.md`. Decisions I made where the brief left room:

1. **Join check is strict equality** (`MCRS|Compat`, `mc-net/src/compat_channel.rs`). A Rust client sends `[1][u32 compat]` BEFORE its
   REGISTER; the network listener (`netio.rs`, real sockets only: the integrated server and the in-process tests are not checked) kicks a
   peer that lists any `MCRS|` channel without a matching compat. Lower / missing: "Outdated client: please update to <version>"; higher:
   "Outdated server: ...". Consequence: from now on every COMPAT bump forces client and server to the same build (a NEWER client is kicked
   by an older server too, the audit had left that open). `<version>` is the server's bundle version when it serves one, else "the server's
   version (compat N)" (no build version is baked into the binaries). Vanilla-protocol clients (no `MCRS|` in a REGISTER) are not checked.
2. **COMPAT 27 -> 28** (new channel, LOD VERSION 2, gated channels, Sugg cap).
3. **`MCRS|Lod` VERSION 2** = codec FORMAT 2; a test (`lod_service_tests`) fails if the channel VERSION is below `mc_lod::codec::FORMAT`.
4. **Sugg answers** are cut at 32000 bytes (items that do not fit are dropped, order kept). `Net::send` also drops (logs, does not panic)
   any packet 250 with more than 32766 data bytes (the reader takes `size < 32767`).
5. **Gated channels** (`mc-server/src/chan_gate.rs`): Spec / Dust / Hook / Bite need a bit from the player's REGISTER, the Custom Painting
   spawn on `MCRS|Art` needs the art registration; all enforced in `Net::send`. A late REGISTER re-sends what was dropped (spectator list,
   dust crosses of held chunks, hooked / biting bobbers, custom painting spawns). The client lists the four new channels in its REGISTER.
6. Launcher: a host manifest with a lower version or compat than the install record is "up to date", never an update (finding 6).
7. `suggest_channel::Kind::of`: an unknown kind decodes as `Other` (finding 7).

Left open (not done): finding 5 (client sends Skin / LOD Hello to servers that never offered them; needs a server REGISTER echo), the
voice `GroupKind` fallback (7), finding 8 is a process rule for builders, finding 9 (server manager card, display only).
