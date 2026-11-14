# worldgen-version-hash (2026-11-14, urgent fix)

Report (build 0.7.11): a dedicated server on an older world stopped at start: `worldgen/versions/0005-206971192855eddd.json: the file's content
hashes to 272c1bcb39b0a419, not the 206971192855eddd in its name (edited?)`.

## Cause
(a) schema drift. STRUCTURES-1 (Nov 12) added `deep.ruins` (default false). `WorldgenConfig::load_stored` completes the stored file from the base, so
the config now has `deep.ruins: false`, and `hash_input` kept it whenever the `deep` section was not the default one (only an all-default `deep`
was stripped). Every version with a changed `deep` section (0003, 0004, 0005 of that world; every deep-preset world) hashed differently than the
name it was written under. Not (b) (the content pack was not involved: the active version failed before any pack step) and not (c) (Studio and
the server share `WorldGenStore`, one rule).

## Decisions
1. `deep.ruins == false` leaves the hash input (like the other additions: `max_height`, cave builder keys ...). Old files hash as written.
2. Worlds made by builds Nov 12-13 (their names were computed WITH `ruins: false`) still match: `matches_stored_hash` accepts the current hash
   and the short-lived form. No world needs rewriting.
3. A version file is identified by the hash in its NAME (chunk stamps carry the same). A file that matches neither form (a hand edit, a future
   drift) is used as it is, with ONE log line (`[worldgen] ...: the file's content hashes to X, not the Y in its name ...`); it no longer
   stops the server. Unparseable / damaged files still refuse (nothing to use). `add_version` of the identical config still rewrites a
   mismatching file (the config in hand is what the name stands for).
4. The detached `ConfigLoader` (chunk blending) follows the same rule (it used to return `None` and silently drop the blend).
5. Rule for future keys: add the key to the hash only when its default must not change old hashes -> strip at the default (see `document.rs`
   `strip_*`); the `[worldgen]` log line is the signal if one is forgotten.

Tests: `crates/mc-worldgen-config/tests/version_hash.rs` (fixture `tests/data/old_world_nov5`, the user's worldgen versions 0-5, no world data),
`crates/mc-server/tests/old_world_versions.rs` (the host starts on it, also with a content pack's world gen part).
