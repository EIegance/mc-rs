## D-pending: World gen extension drops vanilla 1.6.4 compatibility (user 2026-10-26)

The user, for the world gen builder project (docs/extensions/worldgen/PLAN.md): "Stuff like this should not be made attempting to
support the vanilla client or server. It's just our version now." For world height, protocol, storage format, biomes and the
whole worldgen extension there are no vanilla client/server/export constraints (an exception to CLAUDE.md hard rule 3 for this
extension); chunk/region format and packets may change, versioned. Still required: old worlds of our game load and upgrade, and
with the extension off the core behaves exactly as vanilla (every golden identical).

Also recorded by the plan: every chunk carries the config + engine version that generated it, and a version's output is frozen
once used (Rust-vs-Rust golden hashes), because blending (exact continuation) and pristine below-bedrock regeneration re-run old
generators.
