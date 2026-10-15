package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "arrowlone" (D220): a player killed by arrows with no shooter and nothing else. A flat stone stage, difficulty normal (2); no
 * second player. At 60 and 100 an arrow without a shooter (a dispenser's) falls 6 blocks onto the player; its health is set to 1 at 118
 * and a third arrow at 120 kills it: every damage record in the tracker is the arrow's own (not a living attacker), so there is no
 * attacker to name besides the arrow, nobody gets a kill, and {@code setAttacker} never ran. 130 ticks.
 * The records are {@code hdiff}, {@code wfill}, {@code bmarrow i:tick d:x d:y d:z d:dx d:dy d:dz f:force f:scale i:0} and {@code health}.
 * {@code Item.random} is pinned.
 */
final class ScenarioArrowlone extends Scenario {
    int px, py, pz;

    boolean secondPlayer() {
        return false;
    }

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

    void arrow(Ctx c, double x, double y, double z) {
        net.minecraft.entity.projectile.ArrowEntity a = new net.minecraft.entity.projectile.ArrowEntity(c.world, x, y, z);
        a.dispense(0.0, -1.0, 0.0, 1.5F, 1.0F);
        c.world.addEntity(a);
        c.lines.add("bmarrow i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " d:" + d(0.0) + " d:" + d(-1.0) + " d:" + d(0.0) + " f:" + f(1.5F) + " f:" + f(1.0F) + " i:0");
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        standStill(c);
        if (i == 1) {
            c.world.difficulty = 2;
            c.lines.add("hdiff i:1 i:2");
            PotionUtil.pinItemRandom(c, 223);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 3, py, pz - 3, px + 3, py + 10, pz + 3, 0);
            fill(c, px - 3, py - 1, pz - 3, px + 3, py - 1, pz + 3, 1);
        }
        if (i == 60 || i == 100 || i == 120) arrow(c, c.p.x, c.p.y + 6.0, c.p.z);
        if (i == 118) PotionUtil.setHealth(c, 1.0F);
    }
}
