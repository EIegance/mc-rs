package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "wolfmobs" (Q1): a tamed wolf fights mobs, and cave spiders poison mobs. Normal difficulty, a sealed stone room
 * (interior 13 x 4 x 13: dark) round the player (iron sword, Resistance V) with four 3 x 3 cells in its corners that the
 * player cannot see into:
 * <ul>
 * <li>2: the room and the cells ({@code wfill}), the sword, Resistance V; 3: the player's wolf ({@code wtame}: tamed, owner
 * "probe", 20 health); 6: a cave spider with a pig (A), a zombie (B) and a villager (C) in the cells, each spider's walk
 * target (the old AI's) set to the other mob ({@code wtarget i:tick i:attacker i:target}); the spider bites it, poison for 7 seconds
 * (not the zombie: undead).</li>
 * <li>10: a zombie in the arena, hit by the owner at 14 and 34 (the wolf bites it, the zombie fights back); 130: a skeleton
 * (hit at 134, 146); 230: a creeper (hit at 234 and 246: a wolf never attacks a creeper); 329: hard difficulty, 330: a
 * cave spider in the arena (bites the player; the wolf bites it, the spider poisons the wolf); 340: a cave spider and a
 * pig in cell D (poison for 15 seconds on hard).</li>
 * </ul>
 */
final class ScenarioWolfmobs extends Scenario {
    int px, py, pz;
    int wolf, pigA, spA, zomB, spB, vilC, spC, pigD, spD;

    int make(Ctx c, int kind, double x, double z, int mode) {
        return D172.make(c, kind, x, py, z, 0.0F, mode, true).networkId;
    }

    void target(Ctx c, int attacker, int victim) {
        // PathFinderMobEntity.walkTarget (the only field of that class typed Entity; not accessible by name in the jar)
        try {
            for (java.lang.reflect.Field f : net.minecraft.entity.living.mob.PathFinderMobEntity.class.getDeclaredFields()) {
                if (f.getType() == net.minecraft.entity.Entity.class) {
                    f.setAccessible(true);
                    f.set(entity(c, attacker), entity(c, victim));
                }
            }
        } catch (IllegalAccessException e) {
            throw new RuntimeException(e);
        }
        c.lines.add("wtarget i:" + c.i + " i:" + attacker + " i:" + victim);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            c.world.difficulty = 2;
            c.lines.add("hdiff i:1 i:2");
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            D172.fill(c, px - 7, py - 1, pz - 7, px + 7, py + 4, pz + 7, 1, 0);
            D172.fill(c, px - 6, py, pz - 6, px + 6, py + 3, pz + 6, 0, 0);
            // the four cells: two stone walls each
            D172.fill(c, px + 3, py, pz - 6, px + 3, py + 3, pz - 3, 1, 0);
            D172.fill(c, px + 3, py, pz - 3, px + 6, py + 3, pz - 3, 1, 0);
            D172.fill(c, px - 3, py, pz - 6, px - 3, py + 3, pz - 3, 1, 0);
            D172.fill(c, px - 6, py, pz - 3, px - 3, py + 3, pz - 3, 1, 0);
            D172.fill(c, px - 3, py, pz + 3, px - 3, py + 3, pz + 6, 1, 0);
            D172.fill(c, px - 6, py, pz + 3, px - 3, py + 3, pz + 3, 1, 0);
            D172.fill(c, px + 3, py, pz + 3, px + 3, py + 3, pz + 6, 1, 0);
            D172.fill(c, px + 3, py, pz + 3, px + 6, py + 3, pz + 3, 1, 0);
            c.p.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(11, 100000, 4));
            c.lines.add("effect i:2 i:11 i:100000 i:4");
            c.p.inventory.items[0] = new ItemStack(267, 1, 0);
            c.lines.add("aitem i:2 i:0 i:267 i:-1 i:0");
        }
        if (i == 3) {
            wolf = make(c, 95, px + 1.5, pz + 1.5, 2);
            net.minecraft.entity.living.mob.passive.animal.tameable.WolfEntity w = (net.minecraft.entity.living.mob.passive.animal.tameable.WolfEntity) entity(c, wolf);
            w.setTamed(true);
            w.setOwnerName(c.p.getCommandSourceName());
            w.setHealth(20.0F);
            c.lines.add("wtame i:" + i + " i:" + wolf);
        }
        if (i == 6) {
            pigA = make(c, 90, px + 5.5, pz - 5.5, 2);
            spA = make(c, 59, px + 4.5, pz - 4.5, 2);
            zomB = make(c, 54, px - 5.5, pz - 5.5, 2);
            spB = make(c, 59, px - 4.5, pz - 4.5, 2);
            vilC = make(c, 120, px - 5.5, pz + 5.5, 2);
            spC = make(c, 59, px - 4.5, pz + 4.5, 2);
        }
        if (i == 8) {
            target(c, spA, pigA);
            target(c, spB, zomB);
            target(c, spC, vilC);
        }
        if (i == 10) make(c, 54, px + 2.5, pz - 1.5, 0);
        if (i == 14 || i == 34) D172.hitNearest(this, c, net.minecraft.entity.living.mob.monster.ZombieEntity.class, 4.0);
        if (i == 130) make(c, 51, px - 2.5, pz + 1.5, 0);
        if (i == 134 || i == 146) D172.hitNearest(this, c, net.minecraft.entity.living.mob.monster.SkeletonEntity.class, 4.0);
        if (i == 230) make(c, 50, px + 2.5, pz + 2.5, 0);
        if (i == 234 || i == 246) D172.hitNearest(this, c, net.minecraft.entity.living.mob.monster.CreeperEntity.class, 4.0);
        if (i == 329) {
            c.world.difficulty = 3;
            c.lines.add("hdiff i:329 i:3");
        }
        if (i == 330) make(c, 59, px + 2.5, pz - 2.5, 2);
        if (i == 340) {
            pigD = make(c, 90, px + 5.5, pz + 5.5, 2);
            spD = make(c, 59, px + 4.5, pz + 4.5, 2);
        }
        if (i == 342) target(c, spD, pigD);
    }
}
