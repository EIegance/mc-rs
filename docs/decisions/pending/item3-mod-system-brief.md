## Brief: design the extension / mod system (item 3) - DESIGN ONLY, no implementation

Requested by the user 2026-10-18 04:40 UTC, scheduled for an Opus architect ~10:10 UTC (when few agents run).
"Crucial to our final goal." Take time to design it carefully; time spent does NOT mean complexity: prefer a
simpler, clever design where fewer things can break, unless a requirement truly needs more.

### Requirements (user's words, condensed)
1. A robust extension / mod system for the game AND the launcher that allows additions and changes to both client
   and server, with unlimited potential (new content and reworks of any game system or logic).
2. Works in the launcher first (mod list, enable / disable, profiles); in-game management later.
3. Detects and resolves conflicts between mods (two mods changing the same system / id / hook; load order;
   dependencies and versions; incompatible pairs) - tell the user clearly, and resolve automatically where safe.
4. Any game system can be reworked WITHOUT breaking the base install: unloading a mod leaves NO residue in the
   base code or data (worlds created with a mod: define what happens - refuse, strip, or keep inert data, consistent
   with hard rule 3: vanilla export must load in the original client / server, mod-only content stripped or refused
   and the user told exactly what was dropped).
5. Join compatibility: a client joining a server with modifications must be told whether it can interface:
   - needs client changes (example: a new mob = new sounds, textures, model, entity id) -> a standard Rust client
     without the mod, or a vanilla 1.6.4 client, cannot join (or can only join if the server hides that content):
     clear notice before / at join;
   - server-only changes that any client still handles (example: custom world generation) -> vanilla and plain Rust
     clients can join normally.
   Classify mods (and each mod's features) as server-only / client-only / both, and negotiate at login (e.g. via
   the existing custom payload channel + REGISTER mechanism used by K1 skin sharing, or the server ping MOTD for the
   server list) without breaking vanilla clients.

### Context to read (only what you need)
- CLAUDE.md mission and hard rules (bug-for-bug vanilla core; fixes / changes belong in mods; vanilla export).
- docs/REVIEW_2026-10-15.md item 10 ("Mod-loader seams: named ids, height constant, entity extension point").
- docs/PERF.md section 6 (how the perf layer adds behaviour behind a feature + runtime switch without changing the
  vanilla path) - a model for "reworks without residue".
- docs/decisions/pending/item2-renderer-seam.md (the renderer seam spec; mods that add rendering must fit it).
- K1 skin sharing (docs/decisions: k1-skin-sharing) and Q22 server ping for the negotiation channel.
- The crates: mc-core (world, entities, blocks, items, registries / ids), mc-server (host, net, integrated),
  mc-net (packets), client, launcher.

### Deliverable
`docs/decisions/pending/item3-mod-system.md`:
1. Goals / non-goals; the options considered (e.g. Rust dylibs with a stable C ABI, WASM modules with a host API,
   data-only packs + a scripting layer, compile-time features, a hybrid) with an honest trade-off table
   (power, safety, "no residue" guarantees, conflict detection, performance, cross-platform, ease of writing mods),
   and the recommendation with reasons.
2. The model: what a mod is (manifest: id, version, side: client / server / both, dependencies, conflicts,
   permissions, the systems it touches), how it plugs in (registries with namespaced ids, event / hook points,
   override points for whole systems, data packs), how the base game exposes seams without changing vanilla
   behaviour when no mod is loaded (zero-mod build = bit-identical, all oracles pass), how unloading leaves no residue.
3. Conflict detection and resolution (static from manifests + dynamic at registration), load order, versions.
4. Networking / join compatibility: classification, login negotiation, server list display, vanilla-client safety,
   what is sent to whom.
5. Saves: mod data in worlds, removing a mod, vanilla export stripping (hard rule 3).
6. Launcher UX (mod list, profiles, conflict report, join warnings).
7. A staged implementation plan (slices with sizes), the first two slices as ready briefs (.claude/skills/slice/brief.md).
8. Risks and open questions for the user.

### Also, if usage allows (user, 2026-10-18): documentation and comments for mod authors
After the design doc: (a) a modder guide draft `docs/modding/README.md` (+ `docs/modding/AGENTS.md`, a short primer
for AI agents writing mods: where things live, the rules, how to test a mod against the oracles) written from the
design, marked "planned API" where not built yet; (b) doc comments (`//!` module docs and `///` on the key types /
functions) at the places mods will hook into: registries / ids, block / item / entity definitions, the entity and
world tick, world generation, packets / custom payloads, the client renderers, launcher profiles - explaining what
each system does, its vanilla invariants and how it is meant to be extended. Comments only: no behaviour change
(the commit must pass `remote.py clippy --vm gcp` and the coordinator lands it with a full verify). Keep them
accurate and short; match the surrounding comment style.

### Rules
Design only; prototypes only if a tiny compile check settles a question (`remote.py test|clippy --vm gcp`; never
`remote.py verify`). Nothing on the PC if the user is playtesting (check docs/PROGRESS.md / memory). Commits: `docs(decisions): item 3 mod system design`, then (optional) `docs(modding): guide drafts` and
`docs(core): mod-author doc comments at the extension points`. Report <= 250 words to the coordinator.
