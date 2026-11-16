# vox-a5-2: guard look (client only)

- No new packet: the gear already reaches the client by the vanilla equipment packet (A5-1 sets `LivingBase::equipment`), the rank and bandit bits by metadata 17.
  So the look is derived from the equipment: a guard is `Folded` (plain villager, off duty) with nothing held or worn, `Weapon` with a sword/axe/bow in the
  main hand (right arm in the biped's held-item pose, left by the side), `Hang` with armour but no weapon. Old clients keep their humanoid guard.
- Arms: separate 4x8x4 arms on the villager's own arm UV patch (44,22); armour sleeves are the top 8 rows of the 12-row sleeve patch (cut to fit).
- A guard in a chestplate or leggings loses its robe (tunic only), else the robe (0.5 wider) would hide the armour. Boots/helmet leave the robe on.
- Guards and bandits use the blank robe texture until the guard template (A5-8); not the smith's apron.
- Bare-fist swing with no gear: arms switch to `Hang` for the stroke so the punch shows.
- Food held by a guard (meal) is not a weapon: it stays in front of the folded arms (no armour) or is not drawn (armour, arms hang).
- Hat pass (A5-8) is not built yet: "a helmet hides the hat" is that slice's.
- Badge boxes moved to the villager body/head (band 8x2x6, crests half a pixel into the 10-tall head).
