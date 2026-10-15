package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "plates" (D218): pressure plates, weighted plates, tripwire and buttons ticking at random while pressed, and arrows pressing
 * them. A flat stone stage (x -3..+20, z -12..+12 around the player; the stone wall at x +20). All blocks are set with flags 2 (no
 * neighbour updates, no scheduled tick), so a block set pressed is released only by its random tick ({@code Block.tick}).
 * <ul>
 * <li>2: a field of pressed blocks on the floor (z -10..-7, x +1..+15): wooden plates, stone plates, weighted plates (light / heavy),
 * tripwire (plain, attached, suspended); a column of pressed wooden and stone buttons on the wall (x +19, y +1 / +2, z -10..+10 step
 * 2, meta 2 = against the wall) - they release one by one at random;</li>
 * <li>2: a field of idle targets (z +2, x +1..+10): wooden plates, stone plates, weighted plates, tripwires;</li>
 * <li>20: an arrow dropped from 3 blocks above each target (a stuck arrow keeps a wooden plate and a tripwire pressed, and its
 * scheduled ticks and the random ticks re-check them);</li>
 * <li>30: arrows shot along +x at the wall, at the height of the wooden and stone buttons (an arrow beside a wooden button presses
 * it).</li>
 * </ul>
 * The records are {@code wfill i:tick x0 y0 z0 x1 y1 z1 id meta flags} and {@code bmarrow i:tick d:x d:y d:z d:dx d:dy d:dz f:force
 * f:scale}. 260 ticks.
 */
final class ScenarioPlates extends Scenario {
    int px, py, pz;

    static String d(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String f(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id, int meta) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:" + meta + " i:2");
    }

    void arrow(Ctx c, double x, double y, double z, double dx, double dy, double dz) {
        net.minecraft.entity.projectile.ArrowEntity a = new net.minecraft.entity.projectile.ArrowEntity(c.world, x, y, z);
        a.dispense(dx, dy, dz, 1.5F, 1.0F);
        c.world.addEntity(a);
        c.lines.add("bmarrow i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " d:" + d(dx) + " d:" + d(dy) + " d:" + d(dz) + " f:" + f(1.5F) + " f:" + f(1.0F));
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        standStill(c);
        if (i == 1) PotionUtil.pinItemRandom(c, 218);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 3, py, pz - 12, px + 20, py + 6, pz + 12, 0, 0);
            fill(c, px - 3, py - 1, pz - 12, px + 20, py - 1, pz + 12, 1, 0);
            fill(c, px + 20, py, pz - 12, px + 20, py + 4, pz + 12, 1, 0);
            // the field of pressed blocks
            for (int x = px + 1; x <= px + 15; x++) {
                for (int z = pz - 10; z <= pz - 7; z++) {
                    int id, meta;
                    switch (((x + z) % 7 + 7) % 7) {
                        case 0: id = 72; meta = 1; break;
                        case 1: id = 70; meta = 1; break;
                        case 2: id = 147; meta = 3; break;
                        case 3: id = 148; meta = 9; break;
                        case 4: id = 132; meta = 1; break;
                        case 5: id = 132; meta = 5; break;
                        default: id = 132; meta = 3; break;
                    }
                    fill(c, x, py, z, x, py, z, id, meta);
                }
            }
            // the pressed buttons on the wall
            for (int z = pz - 10; z <= pz + 10; z += 2) {
                for (int y = py + 1; y <= py + 2; y++) {
                    fill(c, px + 19, y, z, px + 19, y, z, ((z + y) % 4 == 0) ? 143 : 77, 2 + 8);
                }
            }
            // the idle targets
            for (int k = 0; k < 10; k++) {
                int id = k % 4 == 0 ? 72 : k % 4 == 1 ? 70 : k % 4 == 2 ? 132 : 147;
                fill(c, px + 1 + k, py, pz + 2, px + 1 + k, py, pz + 2, id, 0);
            }
        }
        if (i == 20) {
            for (int k = 0; k < 10; k++) arrow(c, px + 1.5 + k, py + 3.0, pz + 2.5, 0.0, -0.5, 0.0);
        }
        if (i == 30) {
            for (int k = 0; k < 6; k++) arrow(c, px + 14.5, py + 1.9 + (k % 2) * 1.0, pz - 9.5 + 4 * k, 1.0, 0.0, 0.0);
        }
    }
}
