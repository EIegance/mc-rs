# vox-ai-6: free time (M7)

- New key `beats.free-chance` (Schedule page, default 50): percent of slots (`beats.slot-ticks`) in which a wandering adult with an audience
  (`beats.player-range`) has a free-time beat. 0 = vanilla wander.
- Window: base pick is "no pick" and the shifted time is before `schedule.gather-start`: the `Activity::Wander` morning AND the work hours of an adult
  without a job (vanilla wander there too). Nitwits keep their own beats (`beats.nitwit-chance`), children keep following workers.
- Scenes (hash of the slot; a scene without a place hands over to the next, none: vanilla wander): own door (stands INSIDE the nearest village door
  to its bed, looks out), sits 2-4 blocks from the bell, watches a friend at work (stands at a station of an adult within 24 blocks; only from work start),
  visits a friend's door (stands outside the door nearest the friend's bed, looks at it). New beat kinds `K_DOOR`, `K_VISIT`; poses = IDLE/SIT + head.
- No new saved state; the beat is cached in `rt.beats.cur` like the others. Cost: one entity query (24 x 12 blocks) at slot start for the friend scenes, village
  door list for the doors (no block scan).
- A guard off duty and an unemployed-with-no-station villager also get these (any adult that has no pick).
