package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "creeperdisc" (P19): {@code CreeperEntity.die}: a creeper killed with a skeleton as the damage source's attacker drops a random music
 * disc ({@code dropItem(RECORD_13 + nextInt(12), 1)} after the usual drops). A flat stone stage with one walled cell (5 x 5 outside, open
 * at the top, 3 high) per mob, in two rows (z -8 and +8, x pitch 5 from +3): cell 0 holds a skeleton under a roof (the sun would burn it)
 * and cells 1 .. 4 creepers; cell 5 a creeper hit by arrows of the player and cell 6 one hit by arrows nobody shot. From 21 on, every 4th
 * tick up to 81 (never at 40: the second player logs in), an arrow falls from 3 blocks above onto every creeper (where it stands then) (shooter: the skeleton for cells 1 .. 4, the player for 5, none
 * for 6): the creepers of 1 .. 4 die with the skeleton as attacker, and each drops a disc. Difficulty normal (2). {@code Item.random} is pinned.
 * The records are {@code hdiff}, {@code wfill i:tick x0 y0 z0 x1 y1 z1 id meta flags}, {@code bmmob i:tick i:kind d:x d:y d:z f:yaw i:effect
 * i:duration i:amplifier} and {@code bmarrow i:tick d:x d:y d:z d:dx d:dy d:dz f:force f:scale i:shooter} (0 none, 1 the player, 2 the skeleton).
 * 140 ticks.
 */
final class ScenarioCreeperdisc extends Scenario {
    static final int[] KINDS = {51, 50, 50, 50, 50, 50, 50};
    int px, py, pz;
    net.minecraft.entity.living.mob.MobEntity skeleton;
    final net.minecraft.entity.living.mob.MobEntity[] mobs = new net.minecraft.entity.living.mob.MobEntity[KINDS.length];

    static String d(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String f(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:0 i:2");
    }

    int cellX(int k) {
        return px + 3 + 5 * (k % 4);
    }

    int cellZ(int k) {
        return k < 4 ? pz - 8 : pz + 8;
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        standStill(c);
        if (i == 1) {
            c.world.difficulty = 2;
            c.lines.add("hdiff i:1 i:2");
            PotionUtil.pinItemRandom(c, 218);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 3, py, pz - 14, px + 34, py + 10, pz + 14, 0);
            fill(c, px - 3, py - 1, pz - 14, px + 34, py - 1, pz + 14, 1);
            for (int k = 0; k < KINDS.length; k++) {
                int cx = cellX(k), cz = cellZ(k);
                fill(c, cx - 2, py, cz - 2, cx + 2, py + 3, cz + 2, 1);
                fill(c, cx - 1, py, cz - 1, cx + 1, py + 3, cz + 1, 0);
            }
            // the skeleton's cell has a roof
            fill(c, cellX(0) - 2, py + 4, cellZ(0) - 2, cellX(0) + 2, py + 4, cellZ(0) + 2, 1);
        }
        if (i == 5) {
            for (int k = 0; k < KINDS.length; k++) {
                net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(KINDS[k], c.world);
                double x = cellX(k) + 0.5, y = py, z = cellZ(k) + 0.5;
                m.setPositionAndAngles(x, y, z, 0.0F, 0.0F);
                c.world.addEntity(m);
                mobs[k] = m;
                if (k == 0) skeleton = m;
                c.lines.add("bmmob i:" + i + " i:" + KINDS[k] + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(0.0F) + " i:-1 i:10000 i:0");
            }
        }
        if (i >= 21 && i <= 81 && i % 4 == 1) {
            for (int k = 1; k < KINDS.length; k++) {
                double x = mobs[k].x, y = mobs[k].y + 3.0, z = mobs[k].z;
                net.minecraft.entity.projectile.ArrowEntity a = new net.minecraft.entity.projectile.ArrowEntity(c.world, x, y, z);
                a.dispense(0.0, -1.0, 0.0, 1.5F, 1.0F);
                int shooter = k <= 4 ? 2 : k == 5 ? 1 : 0;
                if (shooter == 2) a.shooter = skeleton;
                if (shooter == 1) a.shooter = c.p;
                c.world.addEntity(a);
                c.lines.add("bmarrow i:" + i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " d:" + d(0.0) + " d:" + d(-1.0) + " d:" + d(0.0) + " f:" + f(1.5F) + " f:" + f(1.0F) + " i:" + shooter);
            }
        }
    }
}
