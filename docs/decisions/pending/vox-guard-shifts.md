# vox-guard-shifts: decisions (2026-11-19)

Rule (user: "fine if they do not really sleep, but they still need beds; an easy, intuitive shift-like solution"): see `docs/extensions/villagers/GUARDS-DESIGN.md` section 9.
Code: `crates/mc-core/src/world/vox/shifts.rs` (+ hooks in `duty.rs`, `guards.rs`, `patrols.rs` muster, `schedule.rs` nap pose). No setting, no saved field, no packet.

Decisions the brief did not settle (closest to the spec taken):
1. **Watch = place in the dawn guard list** (sorted uuid hashes): even = night, odd = day; unlisted guard = night. Stable all day (the list is rebuilt once a day at dawn).
2. **Rest windows:** night watch 23000 (`guard.patrol-end`) to 6000 (const NIGHT_REST_END, "about midday"); day watch 12000 (`patrol.muster-start`) to 23000. The old `patrol.sleep-start/-end` window (23500-5000) is no longer read by the guards (`vox_guard_asleep` stays for its test only).
3. **Day duty** (`duty.day-watch-share` count, a different part each day) is drawn from the day watch alone; the night watch is off duty by day after its rest. One-guard village: no day duty at all (the guard is the night watch and naps by day), as the brief says.
4. **Night duty:** every night-watch guard is on duty all night (the old night share of 67 % no longer thins it; the day watch's absence is the thinning). Only the night watch forms patrols.
5. **Full moon night:** no shifts (everyone out, as the playtest rule of the full moon), the morning after all sleep in until `moon.full-sleep-until` (unchanged).
6. **No bed:** the guard naps ungeared at its post in the seated pose; a guard with neither bed nor post carries on with its day (never patrols out of its watch).
7. **Wear:** a guard that ungears at the muster (before 13000) gets no NIGHT_DUTY flag (it was booked for a night it did not work).
8. Screenshots are static scenes (the client draws poses it already had); the behaviour is covered by the tests.
