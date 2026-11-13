# EXT-SORT-8: `MCRS|Sort` one-step path (decisions, 2026-11-11)

- **Scope reversal.** The queue row said DROPPED (user 2026-10-25, client side only); the user's 2026-11-11 message accepted section 16's
  recommendation "server sort-assist ON by default", so the slice is built. The click path is untouched and is the fallback.
- **Setting.** `sort-assist` is a dedicated-only row (Server page, default true, Restart), like `share-skins`; not a client option (the
  client side needs none: it lists the channel while Inventory Sorting is on). The integrated server runs it (`Net::sort_assist` defaults
  true; the dedicated host sets it from `server.properties`; the key is never written back).
- **Wire.** Exactly design 9; the hash is FNV-1a 64 over per slot: id byte, 0 for empty or 1 + item id, size, damage (BE i32 each) and the tag's
  canonical bytes (`kind::canonical_bytes`, length first). The design said "as the packet writes them"; the canonical form is used so the
  client and server agree without writing packets. `n` is at most 254 (255 is the empty mark).
- **Window 0.** An Apply on the player's own window (no container) is accepted (flag bit 0): slots 9..45 only, never the crafting grid or armour.
- **Refusals.** Reasons 1 (stale), 4 (busy), 5 (unsynced) fall back to clicks and keep the path; 2 (not allowed) and 3 (not conserved) mean the
  rules differ, so the path is off for the rest of the connection. 40 ticks without an answer: clicks, path kept.
- **Not an Apply:** a stack on the cursor (the click path puts it down first), a creative sort of window 0 (107 path), a target that is not a
  conserving rearrangement, a plan with nothing to change.
- **Client lists the channel only when Inventory Sorting is on at login** (off = no REGISTER entry, so a server sends it nothing).
- `mc_update::COMPAT` 28 -> 29 (after the integration branch's 28) (new channel).
- Shared planner with the MouseTweaks branch: not touched; this slice adds `assist.rs` next to `plan.rs` and one `Applying` state in the
  executor (no edit of `plan.rs`).
