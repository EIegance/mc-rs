# Stale-light fix moves to a server extension (user, 2026-10-21, playtest 7)

- The fix for vanilla's stale / unupdated lighting becomes a **server extension** (relight on the server, the corrected light is sent
  to every client, so vanilla clients see it too), toggled, default off.
- The **slab shading fix** (VK-S, `slab_shading_fix`) stays client-side.
- The client relight (VK-L, `client_relight`) showed a gap in playtest 7 (ignores block updates: a torch in the dark lit nothing).
  Once the server extension exists it is retired or kept only as a fallback for vanilla servers; decide then.
- QUEUE rows P7-13 / P7-14.
