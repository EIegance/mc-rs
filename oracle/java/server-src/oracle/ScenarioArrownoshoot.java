package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.living.mob.MobEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "arrownoshoot" (D220): arrows with no shooter (a dispenser's: {@code DamageSource.arrow(arrow, null)} makes the arrow its own
 * attacker, a non-living one) and arrows whose shooter has left the world, into walled cells of mobs and onto the player. A flat stone
 * stage at night (15000), hard difficulty (3): 19 walled cells (5 x 5 outside, open at the top, 3 high, a hole of 1 x 1 inside - 3 x 3
 * for the spider and the slime -, so that the arrows hit; two rows at z -8 and +8, x pitch 5 from +3, ten a row) with a skeleton, a zombie, a creeper, a zombie pigman, a spider, a villager, a pig, a slime, a cow, a
 * silverfish, a sheep, a witch, a wolf, an enderman, a chicken, an ocelot, a cave spider, a snow golem and a blaze (cell k holds kind
 * {@code KINDS[k]}); the cell 19 holds a pig, the "ghost": it is removed at 30 and is the shooter of the ghost arrows afterwards (the
 * arrow keeps the removed object as its shooter). The zombie, the pigman and the villager sit at odd cells, which the ghost arrows skip
 * (a reinforcement call and a villager's death by an attacker that left are another matter).
 * <ul>
 * <li>20: an arrow without a shooter falls 6 blocks into every cell; 45: a ghost arrow into the even cells; 55: an arrow shot by the
 * skeleton (alive, in cell 0) into the other even cells (mode 3: a zombie or a pigman would call for help and retaliate); 70: no shooter again;</li>
 * <li>90: every mob's health is set to 1; 95: no-shooter arrows into the odd cells (they die: drops, no experience); 110: ghost arrows
 * into the even cells;</li>
 * <li>the player: no-shooter arrows fall on it at 60 and 100, a ghost arrow at 80; its health is set to 1 at 118 and a no-shooter arrow
 * at 120 kills it (the death message names the arrow).</li>
 * </ul>
 * The records are {@code hdiff}, {@code wtime}, {@code wfill}, {@code bmmob i:tick i:kind d:x d:y d:z f:yaw}, {@code bmarrow i:tick
 * d:x d:y d:z d:dx d:dy d:dz f:force f:scale i:mode} (0: no shooter, 2: the ghost, 3: the skeleton), {@code bmhp i:tick i:index f:health}, {@code
 * bmgone i:tick i:index} and {@code health}. {@code Item.random} is pinned. 140 ticks.
 */
final class ScenarioArrownoshoot extends Scenario {
    static final int[] KINDS = {51, 54, 50, 57, 52, 120, 90, 55, 92, 60, 91, 66, 95, 58, 93, 98, 59, 97, 61, 90};
    static final int GHOST = 19;
    int px, py, pz;
    final MobEntity[] mobs = new MobEntity[KINDS.length];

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
        return px + 3 + 5 * (k % 10);
    }

    static int radius(int kind) {
        return kind == 52 || kind == 55 ? 1 : 0;
    }

    int cellZ(int k) {
        return k < 10 ? pz - 8 : pz + 8;
    }

    /** An arrow falling from (x, y, z) straight down; mode 0: no shooter, 2: the ghost. */
    void arrow(Ctx c, double x, double y, double z, int mode) {
        net.minecraft.entity.projectile.ArrowEntity a = new net.minecraft.entity.projectile.ArrowEntity(c.world, x, y, z);
        a.dispense(0.0, -1.0, 0.0, 1.5F, 1.0F);
        if (mode == 2) a.shooter = mobs[GHOST];
        if (mode == 3) a.shooter = mobs[0];
        c.world.addEntity(a);
        c.lines.add("bmarrow i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " d:" + d(0.0) + " d:" + d(-1.0) + " d:" + d(0.0) + " f:" + f(1.5F) + " f:" + f(1.0F) + " i:" + mode);
    }

    void wave(Ctx c, int parity, int mode) {
        for (int k = 0; k < GHOST; k++) {
            if (parity >= 0 && k % 2 != parity) continue;
            if (mode == 3 && (k == 0 || k % 2 == 1)) continue;
            arrow(c, cellX(k) + 0.5, py + 6.0, cellZ(k) + 0.5, mode);
        }
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        standStill(c);
        if (i == 1) {
            c.world.difficulty = 3;
            c.lines.add("hdiff i:1 i:3");
            c.world.getData().setTimeOfDay(15000L);
            c.lines.add("wtime i:1 l:15000");
            PotionUtil.pinItemRandom(c, 220);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 3, py, pz - 14, px + 54, py + 10, pz + 14, 0);
            fill(c, px - 3, py - 1, pz - 14, px + 54, py - 1, pz + 14, 1);
            for (int k = 0; k < KINDS.length; k++) {
                int cx = cellX(k), cz = cellZ(k);
                fill(c, cx - 2, py, cz - 2, cx + 2, py + 3, cz + 2, 1);
                int r = radius(KINDS[k]);
                fill(c, cx - r, py, cz - r, cx + r, py + 3, cz + r, 0);
            }
        }
        if (i == 5) {
            for (int k = 0; k < KINDS.length; k++) {
                MobEntity m = (MobEntity) net.minecraft.entity.Entities.create(KINDS[k], c.world);
                double x = cellX(k) + 0.5, y = py, z = cellZ(k) + 0.5;
                m.setPositionAndAngles(x, y, z, 0.0F, 0.0F);
                c.world.addEntity(m);
                mobs[k] = m;
                c.lines.add("bmmob i:" + i + " i:" + KINDS[k] + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(0.0F));
            }
        }
        if (i == 30) {
            mobs[GHOST].remove();
            c.lines.add("bmgone i:30 i:" + GHOST);
        }
        if (i == 20 || i == 70) wave(c, -1, 0);
        if (i == 55) wave(c, -1, 3);
        if (i == 45 || i == 110) wave(c, 0, 2);
        if (i == 90) {
            for (int k = 0; k < GHOST; k++) {
                mobs[k].setHealth(1.0F);
                c.lines.add("bmhp i:90 i:" + k + " f:" + f(1.0F));
            }
        }
        if (i == 95) wave(c, 1, 0);
        if (i == 60 || i == 100 || i == 120) arrow(c, c.p.x, c.p.y + 6.0, c.p.z, 0);
        if (i == 80) arrow(c, c.p.x, c.p.y + 6.0, c.p.z, 2);
        if (i == 118) PotionUtil.setHealth(c, 1.0F);
    }
}
