# vox-a5-9: fletchers supply bows to guards (ALPHA5 1.9)

Choices the spec left open (all behind `vox-village-work` + `vox-guards`; off = today's code path):

1. **Where the bow lives**: it stays in the guard post's store (real item damage there, the smiths' way); the guard's hand shows a copy of it and its sword waits in the
   store meanwhile (`fletcher.rs`). Smiths and fletchers therefore see the post exactly as before. A reload with a bow copy in hand is repaired by the next check.
2. **Archer rule**: on duty (night, day watch, alarm) AND a sound bow AND >= 1 arrow in the post store. The shot is `Goal::ProjectileAttack` of the skeleton (20-60 tick
   interval, range 15, speed 1.0), swapped in place of the melee goal, only while the attack goal is idle. The brief said "60-tick interval": I used the vanilla skeleton's
   20..60 (it scales with distance) because the brief also says "like a skeleton". Arrows are vanilla arrow entities with the skeleton's damage formula; not picked up (the
   arrow is consumed from the store).
3. **Wear**: `bow.wear-shot` = 2 points of `gear.durability` (100) per arrow, so a bow is worn (< `gear.repair-below` 30 %) after about 35 arrows. A used-up bow is not shot.
4. **Production**: `fletcher.bows` = 1 and `fletcher.arrows` = 16 per work day, stopping at 2 bows / 64 arrows in the store (constants, not settings). Thinned by the
   village's missing essential links like the smiths. The fletcher repairs the bows in its store with `gear.repair-per-day`.
5. **Delivery**: one walk a day (the existing DELIVERED rule): a bow for a bare post first, else a stack of 16 arrows for a post that holds a bow and < 32 arrows, else a
   sounder bow for a post whose bow is under `gear.repair-below` (the old one walks back to the nearest fletcher station). So a new post gets its bow on day 1 and its arrows
   on day 2. Porters take the same walks (they are given the fletcher's station like a smith's).
6. New config keys (registry rows on "Village work" / "Guard duty"): `fletcher.bows`, `fletcher.arrows`, `bow.wear-shot`. No new item, block or packet: COMPAT unchanged.
7. Not done: a bandit guard (hostile villages) never is an archer (it has no duty system); no skeleton-style bow-draw animation (the hand shows the bow only).
