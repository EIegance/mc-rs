package oracle;

import java.util.Random;

import net.minecraft.util.math.MathHelper;
import net.minecraft.util.math.Vec3d;
import net.minecraft.world.HitResult;

/**
 * Variant "tripwire" (D181): rays through tripwire strings (block 132). At 2 a stone floor (8 x 7) with clear air above
 * it is set ({@code wfill}) and six tripwires are placed in a row with different metadata ({@code wset}: on the ground,
 * powered, suspended, attached to a hook, and the combinations). At 3 vanilla's {@code World.rayTrace} is recorded
 * ({@code tripray}) for vertical rays onto each string, horizontal rays along the row at several heights, rays starting
 * inside a band and 60 seeded random rays. At 4 the strings get other metadata ({@code wset}) and the rays are recorded
 * again at 5. A probe of block-level behaviour only: no player moves, no entities but the player.
 */
final class ScenarioTripwire extends Scenario {
    int px, py, pz;
    final Random r = new Random(7);

    static final int[][] FIRST = {{0, 0}, {1, 0}, {2, 0}, {3, 0}, {4, 0}, {5, 0}};
    static final int[] META_FIRST = {0, 1, 2, 4, 6, 10};
    static final int[] META_SECOND = {2, 3, 5, 6, 12, 15};

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    void wire(Ctx c, int x, int y, int z, int meta) {
        c.world.setBlockWithMetadata(x, y, z, 132, meta, 2);
        c.lines.add("wset i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + meta);
    }

    static String d(double v) {
        return "d:" + Long.toHexString(Double.doubleToRawLongBits(v));
    }

    void ray(Ctx c, double fx, double fy, double fz, double tx, double ty, double tz) {
        Vec3d from = c.world.getVec3dPool().create(fx, fy, fz);
        Vec3d to = c.world.getVec3dPool().create(tx, ty, tz);
        HitResult h = c.world.rayTrace(from, to);
        StringBuilder s = new StringBuilder("tripray i:" + c.i + " " + d(fx) + " " + d(fy) + " " + d(fz) + " " + d(tx) + " " + d(ty) + " " + d(tz) + " ");
        if (h == null) s.append("n");
        else s.append("h i:" + h.x + " i:" + h.y + " i:" + h.z + " i:" + h.face + " " + d(h.facePos.x) + " " + d(h.facePos.y) + " " + d(h.facePos.z));
        c.lines.add(s.toString());
    }

    void rays(Ctx c) {
        for (int[] s : FIRST) {
            double x = px + 2 + s[0], z = pz + s[1] + 0.5;
            double cx = x + 0.5;
            // straight down onto the string, and from inside its band
            ray(c, cx, py + 2.5, z, cx, py - 0.5, z);
            ray(c, cx, py + 0.02, z, cx, py + 3.0, z);
            // along the row, at heights through the bands
            double[] hs = {0.01, 0.05, 0.1, 0.16, 0.3, 0.5, 0.6};
            for (double hgt : hs) ray(c, px + 0.5, py + hgt, z, px + 9.5, py + hgt, z);
        }
        for (int k = 0; k < 60; k++) {
            double fx = px + 1 + 8 * r.nextDouble(), fy = py - 0.5 + 3.5 * r.nextDouble(), fz = pz - 2 + 4 * r.nextDouble();
            double tx = px + 1 + 8 * r.nextDouble(), ty = py - 0.5 + 3.5 * r.nextDouble(), tz = pz - 2 + 4 * r.nextDouble();
            ray(c, fx, fy, fz, tx, ty, tz);
        }
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px + 1, py - 1, pz - 3, px + 8, py - 1, pz + 3, 1);
            fill(c, px + 1, py, pz - 3, px + 8, py + 3, pz + 3, 0);
            for (int k = 0; k < FIRST.length; k++) wire(c, px + 2 + FIRST[k][0], py, pz + FIRST[k][1], META_FIRST[k]);
        }
        if (c.i == 3) rays(c);
        if (c.i == 4) {
            for (int k = 0; k < FIRST.length; k++) wire(c, px + 2 + FIRST[k][0], py, pz + FIRST[k][1], META_SECOND[k]);
        }
        if (c.i == 5) rays(c);
    }
}
