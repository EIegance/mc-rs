package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "arrowmobs" (D218): arrows the player shot (the shooter field is the player) into mobs whose {@code takeDamage} differs from
 * the plain monster's and animal's: endermen (a {@code ProjectileDamageSource}: the enderman teleports instead of taking the damage,
 * and the arrow is not removed), a zombie pigman, a blaze, a wolf, a villager, a zombie, a snow golem, a slime, an ocelot, a
 * silverfish, a witch. A flat stone stage with one walled cell (5 x 5 outside, open at the top, 3 high) per mob so that the mobs do not
 * see the players, in two rows (z -8 and +8, x pitch 5 from +3). At 5 the mobs are added; at 20, 45 and 70 an arrow falls from 6 blocks
 * above into each cell, straight down. Difficulty normal (2). {@code Item.random} is pinned (the arrow's sound).
 * The records are {@code hdiff}, {@code wfill i:tick x0 y0 z0 x1 y1 z1 id meta flags}, {@code bmmob i:tick i:kind d:x d:y d:z f:yaw
 * i:effect i:duration i:amplifier} and {@code bmarrow i:tick d:x d:y d:z d:dx d:dy d:dz f:force f:scale i:shooter}. 140 ticks.
 */
final class ScenarioArrowmobs extends Scenario {
    static final int[] KINDS = {58, 58, 57, 61, 95, 120, 54, 97, 55, 98, 60, 66};
    int px, py, pz;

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
        return px + 3 + 5 * (k % 6);
    }

    int cellZ(int k) {
        return k < 6 ? pz - 8 : pz + 8;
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
        }
        if (i == 5) {
            for (int k = 0; k < KINDS.length; k++) {
                net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(KINDS[k], c.world);
                double x = cellX(k) + 0.5, y = py, z = cellZ(k) + 0.5;
                m.setPositionAndAngles(x, y, z, 0.0F, 0.0F);
                c.world.addEntity(m);
                c.lines.add("bmmob i:" + i + " i:" + KINDS[k] + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(0.0F) + " i:-1 i:10000 i:0");
            }
        }
        if (i == 20 || i == 45 || i == 70) {
            for (int k = 0; k < KINDS.length; k++) {
                double x = cellX(k) + 0.5, y = py + 6.0, z = cellZ(k) + 0.5;
                net.minecraft.entity.projectile.ArrowEntity a = new net.minecraft.entity.projectile.ArrowEntity(c.world, x, y, z);
                a.dispense(0.0, -1.0, 0.0, 1.5F, 1.0F);
                a.shooter = c.p;
                c.world.addEntity(a);
                c.lines.add("bmarrow i:" + i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " d:" + d(0.0) + " d:" + d(-1.0) + " d:" + d(0.0) + " f:" + f(1.5F) + " f:" + f(1.0F) + " i:1");
            }
        }
    }
}
