package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "anvilmobs" (D228): an anvil falling on every kind of mob. Each mob stands in its own one-block shaft (walls of
 * stone, a stone floor); from tick 10 an anvil is set in the air seven blocks above it (it falls, lands: {@code
 * FallingBlockEntity.takeFallDamage} hurts every entity in its box with {@code DamageSource.ANVIL}: 12 damage), and a second
 * one on every other shaft at tick 40, a gravel block (no damage) on the rest. Vanilla's damage path is uniform: every
 * kind's {@code takeDamage} chain runs. Mobs are recorded as {@code mobat}, blocks as {@code wfill}.
 */
final class ScenarioAnvilmobs extends Scenario {
    static final int[] KINDS = {50, 51, 52, 54, 55, 57, 58, 59, 60, 61, 62, 66, 90, 91, 92, 93, 94, 95, 96, 98, 65, 97, 120, 41, 42};
    int px, py, pz;

    int sx(int k) {
        return px - 26 + 4 * (k % 13);
    }

    int sz(int k) {
        return pz + 4 + 5 * (k / 13);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 30, py, pz, px + 30, py + 12, pz + 16, 0, 0);
            PotionUtil.fill(c, px - 30, py - 1, pz, px + 30, py - 1, pz + 16, 1, 0);
            for (int k = 0; k < KINDS.length; k++) {
                int x = sx(k), z = sz(k);
                PotionUtil.fill(c, x - 1, py, z - 1, x + 1, py + 9, z + 1, 1, 0);
                PotionUtil.fill(c, x, py, z, x, py + 9, z, 0, 0);
            }
        }
        if (c.i == 6) {
            for (int k = 0; k < KINDS.length; k++) {
                if (KINDS[k] == 41 || KINDS[k] == 42) {
                    double x = sx(k) + 0.5, y = py, z = sz(k) + 0.5;
                    net.minecraft.entity.Entity e = KINDS[k] == 41 ? new net.minecraft.entity.vehicle.BoatEntity(c.world, x, y, z) : new net.minecraft.entity.vehicle.RideableMinecartEntity(c.world, x, y, z);
                    c.world.addEntity(e);
                    c.lines.add("oent i:" + c.i + " i:" + KINDS[k] + " d:" + D157.d(x) + " d:" + D157.d(y) + " d:" + D157.d(z) + " d:0 d:0 d:0 i:0");
                } else {
                    D157.place(c, KINDS[k], sx(k) + 0.5, py, sz(k) + 0.5, 15.0F * k);
                }
            }
        }
        if (c.i == 10) {
            for (int k = 0; k < KINDS.length; k++) PotionUtil.fill(c, sx(k), py + 7, sz(k), sx(k), py + 7, sz(k), 145, 0);
        }
        if (c.i == 40) {
            for (int k = 0; k < KINDS.length; k++) {
                if (k % 2 == 0) PotionUtil.fill(c, sx(k), py + 4, sz(k), sx(k), py + 4, sz(k), 145, 1);
                else PotionUtil.fill(c, sx(k), py + 4, sz(k), sx(k), py + 4, sz(k), 13, 0);
            }
        }
    }
}
