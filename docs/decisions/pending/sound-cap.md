# VS4 sound cap: priority sound effects capped at 28

Source: voice-sound-audit-1127.md, finding F4 and package VS4.

## What changed
- A sound effect with volume > 1.0 (explosions, thunder, fireworks) is a priority sound.
- A new priority sound is dropped when 28 priority sound effects already play or wait for their file.
- The count is separate from the normal-sound count, so normal sounds still use the existing rule (drop at 28 of any sound effect).
- The old comment at sound.rs "a priority one replaces the oldest" is corrected: nothing is evicted.

## Decisions taken by the builder
1. Priority sounds are dropped (not evicted). The audit says "drop a priority sound when 28 PRIORITY voices already play". This follows the audit, not the paulscode replace-oldest behaviour. The S1 question (which sound is evicted) stays with the parity lane.
2. A priority sound waiting for its file counts toward the 28, as normal sounds already do (SND-FIX S7).
3. Looping entity sounds (`play_entity`) are never priority; the loop path is unchanged.
4. The mixer keeps a cached count (`prio_cached`, `queued_prio`) for the callback-busy case, like `sfx_cached`.
5. `Output::priority_voices` has a default of 0, so outputs without a mixer (NullOutput, test mocks) behave as before.

## Not covered
- The "28 playing, then a normal step is still dropped" case is not unit-tested: the test Spy reports 0 normal sources. It is covered by the existing normal-sound cap path, which is untouched.
- Which priority sound is evicted (S1) is not changed.
