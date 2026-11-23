# VOX Cleric Summon (user 2026-11-23)

Master-level Clerics (level 5, the top villager level) conjure spectral minion versions of mobs to fight for the village. Part of the Villager
Overhaul, own switch `vox_cleric_summon` (Customize Villagers, default ON, NextWorld), server key `vox-cleric-summon`, single-player switch at the same
default (the registry row's `.integrated(..)`). Off: the vanilla / overhaul behaviour, nothing here runs.

## The user's decisions (questionnaire 2026-11-23)

- **When**: only in village fights: while guards fight hostile mobs in the village, or a siege is on. The Cleric keeps a safe distance and casts. The cast is
  visible (arms raised, particles, a sound); no text or GUI (villagers show what they do only through behaviour).
- **Which**: mixed by threat. Zombie brutes against melee crowds, skeleton archers against skeletons or enemies up high, a spider against fast runners.
  Spectral look: tinted and translucent, so they never pass for real mobs.
- **Strength**: 2-3 minions at about half the normal mob's health; gone after 30 s or when the fight ends (poof particles); cooldown about 60 s per Cleric. No
  drops, no XP. They never burn in daylight, never pick up items, never count for mob caps or spawning, are never saved into the world.
- **Targets**: hostile mobs threatening the village; players ONLY if that player attacked villagers or guards (the village's existing aggressor list,
  `archers::vox_aggressor_active`); never other villagers, guards, golems or other minions.
- **Implementation**: the existing mob entity types with a minion flag; the client renders it as a spectral tint (entity metadata slot 29, a protocol
  addition: `mc_update::COMPAT` 51; an older client shows plain mobs, nobody is kicked).

## What the code does (`mc-core/src/world/vox/minions.rs`)

- A level-5 Cleric (not a bandit) decides every 10 ticks. Conditions: a hostile mob (no enderman, no pigman) within 28 blocks and none within 6, near the village
  (inside its radius + 24), and guards of the village with a hostile as their target, or the village's threat in its strike (a siege). Then a cast of 30 ticks
  (the runtime bit `flag::CASTING_NOW`, metadata 17 bit 18: the clients raise the arms; `witchMagic` sparks and a witch cackle), then the conjuring.
- The mix (`mix`): 2 minions, 3 against six or more hostiles. Skeletons or an enemy 3+ blocks above the Cleric: an archer; a spider, silverfish or baby zombie:
  a spider; three or more melee: a brute; the rest brutes. The minions appear 2.5 blocks in front of the Cleric towards the nearest hostile (portal sparks).
- A minion is the real mob (`new_animal`) with `LivingBase::minion`: half the health, `persistent` (no despawn, no mob-cap count), no pickup, no village
  walking or sun fleeing goals, its melee attack on any target, a skeleton with a bow, no vanilla target goals. `section_class::of` makes it a plain `MOB`: no
  guard, golem, flee goal or alarm scan sees it as a monster. `living_die` returns early (no drops, XP, statistics). `write_entity_riding` returns `None` (never saved).
- Every 10 ticks `vox_minions_tick` picks each minion's target (the sticky current one, else the nearest hostile within 20, else the nearest listed aggressor
  player of its village) and ends it: after 30 s, or 3 s with nothing to fight.
- Client: translucent blue-white tint (`entity_render.rs`), the raised-arms pose (`vox_show::cast_pose`).
