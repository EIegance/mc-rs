package oracle;

import net.minecraft.entity.living.mob.MobEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "creepermobs" (D184): explosions hurting mobs, and blast rays through thin blocks. At night (time of day 15000 at 1)
 * a stone floor eight thick (x -12..+62, z -20..+45 around the player, clear air above, trees and all) is set at 2 and groups stand on it,
 * far from the player (the hostile ones do not see it). Group A (20 east, 9 north): a zombie, a cow, a bat, a pig and a
 * skeleton around a primed TNT with no igniter (fuse 20, spawned at 5). Group B (20 east, 10 south): a zombie pigman, a
 * villager, a sheep and a zombie around a primed TNT lit by the player (the igniter): the blast's attacker is a player.
 * Both TNTs have blocks of the classes whose shape a ray reads (pistons, signs, ladders, levers, buttons, trap doors,
 * stems, tripwire hooks, carpets, pressure plates, cocoa, daylight detectors) in the cells around them. Eight more TNTs
 * (columns 34 and 54 east) have eight sheep each (on the axes at 4, on the diagonals at 3 and 3) and a shape block in each of the
 * eight cells of the first ring (where the rays are highest above the sheep's feet), and one block per cell on the axes at 2 and 3. At 30 a creeper stands 9 blocks east of the
 * player, which walks up to it and explodes beside a cow, a pig and a sheep placed next to the player at 28
 * ({@code placeMobs}); the cow is fed wheat at 31 (in love: the blast ends it). More groups (TNT unlit, spawned at 5): C (20 east,
 * 28 south) a wolf, a horse, an ocelot, a mooshroom, a squid, a slime, a magma cube and a silverfish 7 blocks away, D (44 east,
 * 40 south) an iron golem, a snow golem and a villager; group B gets a silverfish too. A monster egg block stands 6 blocks
 * beyond each silverfish, on a dirt floor (on stone it would hide in it): the lit blast starts its call for help, the unlit one does not. The static {@code Item.random} is pinned (seed 184). 130 ticks, the second player joins at 40.
 * Left out on purpose: an enderman (it teleports to the player and keeps the creeper that hurt it as a stale walk target),
 * skulls and the end portal (an item touching the portal; not ported).
 */
final class ScenarioCreepermobs extends Scenario {
    int px, py, pz;
    int[] near;
    final java.util.Set<Integer> hashed = new java.util.HashSet<Integer>();

    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    void mob(Ctx c, int kind, double x, double y, double z) {
        MobEntity m = (MobEntity) net.minecraft.entity.Entities.create(kind, c.world);
        m.setPositionAndAngles(x, y, z, 0.0F, 0.0F);
        c.world.addEntity(m);
        c.lines.add("cmob i:" + c.i + " i:" + kind + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z));
    }

    void tnt(Ctx c, double x, double y, double z, boolean lit) {
        net.minecraft.entity.PrimedTntEntity t = new net.minecraft.entity.PrimedTntEntity(c.world, x, y, z, lit ? c.p : null);
        t.fuseTimer = 20;
        c.world.addEntity(t);
        c.lines.add("ctnt i:" + c.i + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " i:" + (lit ? 1 : 0));
    }

    /** (id, metadata) of the blocks around the two TNTs: the classes whose shape a ray reads (D184). */
    static final int[][] SHAPES = {
        {70, 0}, {72, 0}, {147, 0}, {148, 0}, {127, 0}, {127, 5}, {127, 10}, {151, 0}, {68, 0}, {68, 1},
        {33, 0}, {33, 1}, {33, 2}, {33, 11}, {33, 12}, {33, 5}, {29, 8}, {29, 1}, {34, 0}, {34, 1}, {34, 2}, {34, 3}, {34, 4}, {34, 5},
        {63, 0}, {63, 8}, {68, 2}, {68, 3}, {68, 4}, {68, 5}, {65, 2}, {65, 3}, {65, 4}, {65, 5},
        {69, 1}, {69, 2}, {69, 3}, {69, 4}, {69, 5}, {69, 6}, {69, 7}, {69, 0}, {69, 9}, {69, 12}, {33, 13}, {29, 11}, {34, 8}, {34, 13},
        {77, 1}, {77, 2}, {77, 3}, {77, 4}, {77, 9}, {143, 3}, {143, 12}, {96, 0}, {96, 4}, {96, 8}, {96, 13}, {104, 0}, {104, 5}, {105, 3}, {105, 7}, {105, 0},
        {131, 1}, {131, 2}, {96, 1}, {96, 6}, {131, 0}, {131, 1}, {131, 2}, {131, 3}, {66, 1}, {66, 5}, {50, 1}, {50, 3}, {50, 0}, {69, 7}, {171, 0}, {171, 5},
        {50, 5}, {66, 0}, {83, 0}, {106, 1}, {55, 3}, {92, 0}, {118, 2}, {117, 0},
    };

    /** The blocks on the axes (they lie on the rays to the mobs) first, then on the rest of the three rings (Chebyshev radius
     * 1..3) around each TNT's cell, at the height of the mobs' feet. */
    static final int[][] AXIS = {
        {65, 2}, {65, 3}, {65, 4}, {65, 5}, {77, 1}, {77, 2}, {77, 3}, {77, 4}, {143, 9}, {96, 0}, {96, 4}, {96, 8},
        {104, 3}, {105, 5}, {131, 0}, {131, 3}, {131, 1}, {131, 2}, {69, 7}, {69, 1}, {69, 3}, {171, 0}, {171, 5}, {171, 15},
    };

    void rings(Ctx c) {
        int k = 0, a = 0;
        for (int g = 0; g < 2; g++) {
            int cx = px + 20, cz = g == 0 ? pz - 9 : pz + 10;
            for (int r = 1; r <= 3; r++) {
                for (int dx = -r; dx <= r; dx++) {
                    for (int dz = -r; dz <= r; dz++) {
                        if (Math.max(Math.abs(dx), Math.abs(dz)) != r) continue;
                        int[] v = (dx == 0 || dz == 0) ? AXIS[a++ % AXIS.length] : SHAPES[k++ % SHAPES.length];
                        c.world.setBlockWithMetadata(cx + dx, py, cz + dz, v[0], v[1], 2);
                        c.lines.add("wblock i:" + c.i + " i:" + (cx + dx) + " i:" + py + " i:" + (cz + dz) + " i:" + v[0] + " i:" + v[1]);
                    }
                }
            }
        }
    }

    /** Cells of the TNTs of the eight shape groups (two columns of four). */
    int[][] shapeGroups() {
        int[][] g = new int[8][];
        for (int col = 0; col < 2; col++) for (int row = 0; row < 4; row++) g[col * 4 + row] = new int[]{px + (col == 0 ? 34 : 54), pz - 9 + 14 * row};
        return g;
    }

    /** Around each shape group's TNT, the eight cells of the first ring carry eight blocks of the shape list (a ray from the
     * TNT crosses the first cell where it is highest above the mobs' feet), and the axes out to three cells one block each
     * of the other list. */
    void shapeBlocks(Ctx c) {
        int k = 0, n = 0;
        int[][] ring = {{1, 0}, {-1, 0}, {0, 1}, {0, -1}, {1, 1}, {-1, 1}, {1, -1}, {-1, -1}};
        int[][] dirs = {{1, 0}, {-1, 0}, {0, 1}, {0, -1}};
        for (int[] g : shapeGroups()) {
            for (int[] d : ring) {
                int[] v = SHAPES[(18 + n++) % SHAPES.length];
                int x = g[0] + d[0], z = g[1] + d[1];
                c.world.setBlockWithMetadata(x, py, z, v[0], v[1], 2);
                c.lines.add("wblock i:" + c.i + " i:" + x + " i:" + py + " i:" + z + " i:" + v[0] + " i:" + v[1]);
            }
            for (int r = 2; r <= 3; r++) {
                for (int[] d : dirs) {
                    int[] v = AXIS[k++ % AXIS.length];
                    int x = g[0] + d[0] * r, z = g[1] + d[1] * r;
                    c.world.setBlockWithMetadata(x, py, z, v[0], v[1], 2);
                    c.lines.add("wblock i:" + c.i + " i:" + x + " i:" + py + " i:" + z + " i:" + v[0] + " i:" + v[1]);
                }
            }
        }
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) {
            c.world.getData().setTimeOfDay(15000L);
            PotionUtil.pinItemRandom(c, 184);
            c.p.inventory.items[0] = new net.minecraft.item.ItemStack(296, 4, 0);
            c.lines.add("give i:" + c.i + " i:0 i:296 i:4 i:0");
        }
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 12, py - 8, pz - 20, px + 62, py - 1, pz + 45, 1);
            fill(c, px - 12, py, pz - 20, px + 62, py + 24, pz + 45, 0);
        }
        if (c.i == 3) {
            rings(c);
            shapeBlocks(c);
            int[][] eggs = {{px + 7, pz + 10}, {px + 7, pz + 28}};
            // a dirt floor (nine by nine) under each silverfish: on stone it would hide in it within a few ticks
            fill(c, px + 9, py - 1, pz + 6, px + 17, py - 1, pz + 14, 3);
            fill(c, px + 9, py - 1, pz + 24, px + 17, py - 1, pz + 32, 3);
            for (int[] e : eggs) {
                c.world.setBlockWithMetadata(e[0], py, e[1], 97, 0, 2);
                c.lines.add("wblock i:" + c.i + " i:" + e[0] + " i:" + py + " i:" + e[1] + " i:97 i:0");
            }
        }
        if (c.i == 4) {
            double ax = px + 20.5, az = pz - 8.5, bx = px + 20.5, bz = pz + 10.5, y = py;
            mob(c, 54, ax + 5, y, az);
            mob(c, 92, ax, y, az + 7);
            mob(c, 65, ax - 4.5, y + 1.5, az);
            mob(c, 90, ax, y, az - 6);
            mob(c, 51, ax + 4, y, az + 4);
            mob(c, 57, bx + 4, y, bz);
            mob(c, 120, bx - 5, y, bz);
            mob(c, 91, bx, y, bz - 5);
            mob(c, 54, bx + 4, y, bz + 4);
            mob(c, 60, bx - 7, y, bz);
            double cx = px + 20.5, cz = pz + 28.5;
            mob(c, 95, cx + 3, y, cz);
            mob(c, 100, cx, y, cz + 4.5);
            mob(c, 98, cx - 3.5, y, cz + 3);
            mob(c, 96, cx + 3.5, y, cz - 3.5);
            mob(c, 94, cx - 3, y, cz - 3);
            mob(c, 55, cx + 2, y, cz + 2);
            mob(c, 62, cx - 2, y, cz - 4);
            mob(c, 60, cx - 7, y, cz);
            double dx = px + 44.5, dz = pz + 40.5;
            mob(c, 99, dx + 3, y, dz);
            mob(c, 97, dx - 3, y, dz);
            mob(c, 120, dx, y, dz - 3);
            D167.hashes(c, hashed);
        }
        if (c.i == 4) {
            for (int[] g : shapeGroups()) {
                double gx = g[0] + 0.5, gz = g[1] + 0.5;
                mob(c, 91, gx + 4, py, gz);
                mob(c, 91, gx - 4, py, gz);
                mob(c, 91, gx, py, gz + 4);
                mob(c, 91, gx, py, gz - 4);
                mob(c, 91, gx + 3, py, gz + 3);
                mob(c, 91, gx - 3, py, gz + 3);
                mob(c, 91, gx + 3, py, gz - 3);
                mob(c, 91, gx - 3, py, gz - 3);
            }
        }
        if (c.i == 5) {
            for (int[] g : shapeGroups()) tnt(c, g[0] + 0.5, py + 0.5, g[1] + 0.5, false);
            tnt(c, px + 20.5, py + 0.5, pz - 8.5, false);
            tnt(c, px + 20.5, py + 0.5, pz + 10.5, true);
            tnt(c, px + 20.5, py + 0.5, pz + 28.5, false);
            tnt(c, px + 44.5, py + 0.5, pz + 40.5, false);
        }
        if (c.i == 28) near = placeMobs(c, 92, 90, 91);
        if (c.i == 31) interact(c, near[0], 0);
        if (c.i == 30) mob(c, 50, px + 9.5, py, pz + 0.5);
    }
}
