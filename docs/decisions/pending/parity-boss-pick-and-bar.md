## D-pending: client picks the ender dragon's parts and fireballs through GameRenderer.pick; boss bar shows the display name

**What.** `name_target::targeted_any` is the entity half of `GameRenderer.pick` (collision filter, per-entity pick radius: 0.1, a
fireball's 1.0, vehicle / inside-box quirks kept). A dragon has no collision of its own; its 7 parts follow it in the list, each a
target with the id `network_id + 1 + k` (the ids the server resolves in `handle_interact_entity`). `pick_remote_entity` (attack / use
packets) and `targeted` (name tags, living only) both sit on it. `boss_bar_update` now takes the boss' custom name: the bar draws it as
typed, else the translated `entity.WitherBoss.name` / `entity.EnderDragon.name` (`BossBar.update` = `getDisplayName()`).

**Why.** Melee on the dragon was impossible in our client (the crosshair passed through, no attack packet); deflecting a fireball
needed a near-exact hit; a name-tagged wither still showed "Wither". Found by `parity-read-bosses.md` (P1, P2).

**Alternatives.** Keep a separate loop in `remote.rs` (two copies of the pick rules drift); rejected.

**Evidence.** Client unit tests on the VM: name_target (dragon head / body / wing ids, no name tag for a part, block hiding a part,
fireball border) and `the_boss_bar_shows_the_custom_name_else_the_translated_kind`: 22 passed, 0 failed (checked + release).
Clippy OK. Not covered: a live dragon fight (no client-side oracle).

**P3 (charged skull 0.8 cap leaking into crystal / cart blasts).** Already fixed on branch worktree-agent-ad62d6f1c2f9f2344: the flags
are put away (`own_source_flags`) before the entity loop of the blast and restored after it; `explosion.rs` untouched here.
