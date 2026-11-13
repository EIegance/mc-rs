# Protocol / version-skew audit (2026-11-11, read-only, COMPAT 27)

Scope: crates/mc-net, mc-server (netio, handler, *_net, tracker), client net_client + game/remote, mc-update, launcher, installer.
Ranked most severe first. "Old" / "new" = a Rust build with a lower / higher `mc_update::COMPAT`.

## Findings

1. **No compat check at join; COMPAT protects only the ping path** (high confidence, HIGH).
   `netio.rs:496` checks only protocol 78. COMPAT travels only in the ping suffix (`netio.rs:551-558`), added only when the server has a
   signed bundle (`mc_serve.rs:319-341`; dev build / `serve-client-updates` off / empty `updates/` = nothing), and dropped silently when
   motd + suffix > 256 UTF-16 units (`netio.rs:555`). LAN / integrated servers never announce (`netio.rs:128` `updates: None`). The client
   skips the check with `update_from_servers` off or no key (`client/src/server_update.rs:28`), after a 2.5 s probe timeout (`:25`), or via
   the launcher's Skip (`launcher/src/prelaunch.rs:213`). A newer client on an older server is always let in (`announce.rs:55` is `>`).
   Effect: an old client gets ids 240-249 -> "Bad packet id" disconnect mid-play, or new block/biome/item ids drawn wrongly; a new client
   meets old formats (see 2). Fix: the client sends `MCRS|Compat [1][u32 compat]` right after its REGISTER; the server kicks a client that
   registered MCRS channels with a lower (or missing) compat: "Outdated client! Join from the server list to update". Vanilla clients send
   no REGISTER and are untouched. Optional: the client warns when the server's announced compat is lower than its own.

2. **`MCRS|Lod` kept VERSION 1 across LOD codec FORMAT 1 -> 2** (high on mechanism, medium on visible effect, MED-HIGH).
   `mc-lod/src/codec.rs:24` (commit 9b6cf8745, COMPAT 27) vs `mc-net/src/lod_channel.rs:25`. Section payloads are the store's raw bytes.
   Old client + new server (finding 1 lets it in), or new client + old server (COMPAT lets it in): every section fails
   `lod_ingest.rs:413` (error counted), the `ColumnEnd` still lands the node (`:416`), so the client keeps empty LOD there, never asks again,
   and does not build its own because the session is server-fed. Fix: bump `lod_channel::VERSION` to 2 (old peers then ignore Hello/Caps and
   self-build), or put the codec FORMAT in Hello and Caps and let the server answer only a matching one.

3. **Packet 250 length wraps above 32767** (medium confidence, MED). `packets.rs:1719` writes `size as i16`; the reader (`:1711`) takes data
   only for `0 < size < 32767`, so the rest of the payload is parsed as packets -> desync and disconnect. Art, content and LOD cap at 32000,
   others at 16 KiB, but `MCRS|Sugg` answers have no byte cap: 200 items x (text + detail, 400 B each) ~ 160 KB
   (`suggest_channel.rs:180-195`; the server caps only the count, `commands/suggest.rs:357,376,402`). `MCRS|Spec` is count-capped only
   (`spec_channel.rs:16`). Fix: refuse (debug_assert + drop) any CustomPayload over 32767 in `Net::send`; cap the Sugg encode at ~32000 bytes.

4. **Server sends extension channels to peers that never registered them** (high confidence, MED). `MCRS|Spec` goes to every player
   (`spectator.rs:90-99`), `MCRS|Dust` to every viewer (`tracker.rs:645-660, 1062-1070`), `MCRS|Hook` / `MCRS|Bite` to every tracker
   (`tracker.rs:1991-2002`), and the Custom Painting spawn rides `MCRS|Art` to every tracker (`tracker.rs:1609-1623`), gated only by the
   server switch (compare `art_net.rs:870`, `ench_net.rs:34`, `biome_net.rs:73`). Vanilla 1.6.4 ignores unknown channels, so harmless today,
   but it breaks "vanilla peers get nothing extra" and an old-art client is sent v3 spawns it refuses (invisible painting). Fix: add the
   four channels to the client REGISTER list and gate on a per-player channel bitset.

5. **Client sends extension payloads to servers that never offered them** (high, LOW). Skin upload is unconditional
   (`net_client/mod.rs:826`); the LOD Hello goes to any server with LOD + Vulkan on (`game/remote.rs:1441`). Vanilla servers ignore them.
   Fix (with 1): the server answers REGISTER with its own REGISTER; the client sends extras only for channels the server listed.

6. **Launcher suite update offers downgrades** (high on code path, LOW: needs a click). `launcher/src/suite_ctl.rs:122` treats any
   *different* version as newer; the suite manifest's `compat` (`suite.rs:50`) is never compared; the host is plain HTTP, so a replayed old
   signed manifest is offered as an update. Fix: refuse when `version_tuple` or `compat` is lower than the install record's, unless the user
   picks an explicit "Install older build". (SRV-UPDATE bundles are fine: `bundle.rs:145-151` needs compat > own and >= the server's.)

7. **Enums without a fallback** (medium, LOW). `suggest_channel.rs:53` `Kind::of` and `mc-voice/src/control.rs:95` `GroupKind::of` return None
   on a new value, so one new kind makes an older peer refuse the whole Answer / group message. Fix: map unknown to `Other` / skip the row.

8. **Process: layouts changed under an unchanged channel VERSION** (high, LOW today). Voice Hello gained a flags byte at control VERSION 1
   (0763aae95); art WriteDisc / WritePainting grew at art VERSION 1 (aed98d3e8, e248b109b); LOD (finding 2). They are safe only because
   decoders check the exact length (LOD's inner blob is not). The modern-trapdoor hinge change (7e6989f18) changed client prediction
   under the same COMPAT 27 and Ext flag (brief misprediction on older 27 clients). Rule for builders: a layout or prediction change
   bumps the channel VERSION (or adds an Ext bit) as well as COMPAT.

9. **Server Manager uses its own COMPAT** for the card and accepts bundles below the server's compat (`server-manager/src/client_update.rs:14,
   72-88`); the server's refresh skips them later (`mc-update/src/server.rs:221`). Display only (LOW).

## Clean
- Proto2: every byte-y packet is routed by row (`proto2_net.rs:453-482`, `chunk_map.rs:233-237` core, `:325-356` bands, `tracker.rs:959-965`
  sleep); the echo must equal the announced bounds (`proto2_net.rs:216`); a dimension change resets both sides (`proto2_net.rs:241-248`,
  `net_client/mod.rs:1276`); v2 input is refused unless active (`handler.rs:740-760`); C2S ids are whitelisted (`netio.rs:88`).
- Ranges: bounds are -128..512 at most (`bounds.rs:41-55`), so i16 bounds/rows, i8 section indices and the short y of 54/130/132 fit;
  MAX_SECTIONS 24 (proto2) and 40 (biomes) match. Entity ids are i32 everywhere; channel coords are i32; far distance clamped
  (`far_ring.rs:38`); LOD Hello clamped to u16; network NBT budget 2 MiB (`nbt.rs:53`).
- Ext v1/v2, Art v3 (old peers refused whole, `art_channel.rs:1309-1326`), Biomes v2, Ench, Chunks, Far, Voice: exact version + length
  decode; unknown backport bits masked (`mc-backports/src/features.rs:219`); content packs keep unknown sections with a warning (`pack.rs:608`).
- Unknown mob / object types and painting motives are ignored (`net_client/mod.rs:1324-1342`); voice 248 only to and from registered
  connections (`voice_net.rs:221,253`); pick / vehicle sends gated on the server's backport bits.
- SRV-UPDATE: signed manifest, compat > own and >= server's, size-limited, no downgrade path.
