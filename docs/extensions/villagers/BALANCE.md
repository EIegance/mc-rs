# Villager balance report (alpha 4, package A4-7)

Tool: `world/vox/balance_report.rs` (a no-op test; `testpar` has no `--ignored`, so it runs only with `BALANCE_REPORT=1`):
`python -I tools/scripts/remote.py test --summary -- --profile release -p mc-core -k balance_report --env BALANCE_REPORT=1`.
`--summary` cuts the panic text (the report); read the whole table in the test's log on the VM (`remote.ssh`, see the file name in the summary).
Fixture: 30 villagers in huts around a bell and a chest of 24 bread (4 guards, 20 traders at their workstations, 6 unemployed), the player on the
plaza, 10 days, one zombie each night at the plaza. The fixture has no farmland, shelves or the like, so **no level moves** (needs stay unmet): level
rates are not judged here; the price table is (every profession and level, 8 cycles x 12 villagers at H 50, 24 adults, m 1.22).

## Per day (after the change; a 3-zombie night first run killed all 4 guards and the village by day 9, so the fixture sends one)
| day | H = needs+safety+leisure | larder pts | guard morale avg (min..max) | patrols / coverage | buy payout / cycle (E) |
|---|---|---|---|---|---|
| 1 | 57 = 25+25+7 | 96 | 50 (50..50) | 0 / 0 % | 513 |
| 2 | 46 = 18+21+7 | 0 | 52 (35..60) | 1 / 25 % | 450 |
| 3 | 58 = 30+21+7 | 0 | 56 (35..80) | 1 / 25 % | 325 |
| 5 | 36 = 18+11+7 | 0 | 48 (20..100) | 1 / 25 % | 297 |
| 8 | 31 = 18+6+7 | 0 | 40 (25..85) | 1 / 25 % | 168 |
| 10 | 37 = 19+11+7 | 0 | 53 (35..100) | 1 / 25 % | 264 |

Read: morale moves both ways (kills +10, 2 kill-less nights -15; 5..100 over the run, mean about 50); H follows needs and patrol safety; the
larder is eaten on day 1 and nothing refills it because the fixture has no farm (a fixture limit, not a rate); buy payouts fall with the stock when
H drops. Nothing runs away or sticks.

## Fix (one)
| item | before | after | why |
|---|---|---|---|
| armorer / weaponsmith L2 bell (`trades.rs` `BELL_E`) | 36 E base (44 E at m 1.22) | 4 E (5 E at m 1.22) | 36 E for a bell was dearer than the 5-gold recipe it replaces (spec A4-7) |

Balance-review items 5-6 are already shipped: L5 is kept at `levels.happiness-l5` - 15 (`levels.rs` `L5_KEEP_MARGIN`), a need counts when met on either of
the last 2 days (`flags_prev`), the first bad day only warns (`Bad { days_left }`), the second halves the progress (`levels.bad-day-halves`).

## Seen, left alone
- Top prices at L5 (m 1.22): fisherman 152, fletcher 182, librarian 292 (a rare book), leatherworker 122, toolsmith 109, weaponsmith/armorer 98: "very expensive" is the user's round-10 wish.
- A tier-1 librarian can sell a 73 E book (the price follows the enchantment level, books double per level: round 14).
