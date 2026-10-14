package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "tntcrater" (D204): the craters of primed TNT (power 4) in mixed terrain. At 2 a stone floor (x +8..+62, z -20..+45
 * around the player, eight thick) with clear air above is set, and six 19 x 19 x 19 cubes (radius 9) are built in it, each
 * with a primed TNT in its middle at 5:
 * <ol>
 * <li>layers: stone, dirt, sand, gravel, cobblestone, planks and glass in layers three thick, the TNT in the gravel layer;</li>
 * <li>shield: stone with a plane of obsidian two cells east, a plane of glass three west, bedrock, obsidian on two diagonals,
 * a water cell and a sand cell, dirt beyond the obsidian;</li>
 * <li>water: stone with a slab of water two cells above the TNT and a column of water three cells east;</li>
 * <li>chain: stone with the 26 neighbours of the TNT cell lit TNT blocks, a tunnel of TNT blocks east, and a pair behind
 * obsidian;</li>
 * <li>offset: a random mix (dirt, sand, gravel, cobblestone, planks, glass, logs, leaves, sandstone, clay, ...) with the TNT in
 * a 3 x 3 x 3 pocket at (x + 0.37, y + 0.58, z + 0.91) of the cell;</li>
 * <li>mix: a random mix with tough blocks (obsidian, bedrock, iron, bookshelves, water, lava, panes, fences).</li>
 * </ol>
 * Twenty-four flat sites (4 columns by 6 rows, 12 apart, north of the cubes) with a TNT each (at the middle of the block above the floor) on a plain dirt floor. Four blasts in the natural terrain west of the player: buried 3 and 6 below the surface, on the surface, and three TNTs
 * together at different fuses. The cubes are recorded as {@code wbox i:tick i:x0 i:y0 i:z0 i:x1 i:y1 i:z1 x:hex} (id and
 * metadata per cell, x outer, y, z inner; flags 2), the TNTs as {@code ctnt i:tick d:x d:y d:z i:fuse}, and at the end each
 * region's blocks as {@code crater i:tick i:x0 i:y0 i:z0 i:x1 i:y1 i:z1 x:hex}. The primed TNTs have no igniter.
 */
final class ScenarioTntcrater extends Scenario {
    int px, py, pz;
    final java.util.List<int[]> dumps = new java.util.ArrayList<int[]>();

    boolean secondPlayer() {
        return false;
    }

    static String hexd(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    /** A box of cells given by a generator, recorded as one wbox line. */
    interface Gen {
        int[] at(int dx, int dy, int dz);
    }

    void box(Ctx c, int cx, int cy, int cz, int r, Gen g) {
        int x0 = cx - r, y0 = cy - r, z0 = cz - r, x1 = cx + r, y1 = cy + r, z1 = cz + r;
        byte[] b = new byte[(x1 - x0 + 1) * (y1 - y0 + 1) * (z1 - z0 + 1) * 2];
        int k = 0;
        for (int x = x0; x <= x1; x++) {
            for (int y = y0; y <= y1; y++) {
                for (int z = z0; z <= z1; z++) {
                    int[] v = g.at(x - cx, y - cy, z - cz);
                    c.world.setBlockWithMetadata(x, y, z, v[0], v[1], 2);
                    b[k++] = (byte) v[0];
                    b[k++] = (byte) v[1];
                }
            }
        }
        c.lines.add("wbox i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " " + ServerProbe.hex(b));
        dumps.add(new int[]{x0, y0, z0, x1, y1, z1});
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    void tnt(Ctx c, double x, double y, double z, int fuse) {
        net.minecraft.entity.PrimedTntEntity t = new net.minecraft.entity.PrimedTntEntity(c.world, x, y, z, null);
        t.fuseTimer = fuse;
        c.world.addEntity(t);
        c.lines.add("ctnt i:" + c.i + " d:" + hexd(x) + " d:" + hexd(y) + " d:" + hexd(z) + " i:" + fuse);
    }

    static int[] b(int id) {
        return new int[]{id, 0};
    }

    static final int[] STONE = {1, 0}, AIR = {0, 0};

    void dump(Ctx c, int[] d) {
        byte[] b = new byte[(d[3] - d[0] + 1) * (d[4] - d[1] + 1) * (d[5] - d[2] + 1) * 2];
        int k = 0;
        for (int x = d[0]; x <= d[3]; x++) {
            for (int y = d[1]; y <= d[4]; y++) {
                for (int z = d[2]; z <= d[5]; z++) {
                    b[k++] = (byte) c.world.getBlock(x, y, z);
                    b[k++] = (byte) c.world.getBlockMetadata(x, y, z);
                }
            }
        }
        c.lines.add("crater i:" + c.i + " i:" + d[0] + " i:" + d[1] + " i:" + d[2] + " i:" + d[3] + " i:" + d[4] + " i:" + d[5] + " " + ServerProbe.hex(b));
    }

    void build(Ctx c) {
        fill(c, px + 8, py - 8, pz - 20, px + 62, py - 1, pz + 45, 1);
        fill(c, px + 8, py, pz - 20, px + 62, py + 24, pz + 45, 0);
        final int cy = py + 10;
        // 1: layers
        box(c, px + 20, cy, pz - 8, 9, new Gen() {
            public int[] at(int dx, int dy, int dz) {
                if (dx == 0 && dy == 0 && dz == 0) return AIR;
                int[] pal = {1, 3, 12, 13, 4, 5, 20};
                return b(pal[(dy + 9) / 3]);
            }
        });
        // 2: the shield
        box(c, px + 42, cy, pz - 8, 9, new Gen() {
            public int[] at(int dx, int dy, int dz) {
                if (dx == 0 && dy == 0 && dz == 0) return AIR;
                boolean in = Math.abs(dy) <= 3 && Math.abs(dz) <= 3;
                if (dx == 2 && in) return b(49);
                if (dx > 2) return b(3);
                if (dx == -3 && in) return b(20);
                if (dx == 0 && dy == 2 && dz == 0) return b(7);
                if (dx == -2 && dy == -2 && (dz == -2 || dz == 2)) return b(49);
                if (dx == 0 && dy == 0 && dz == 3) return b(9);
                if (dx == 0 && dy == 1 && dz == 3) return b(12);
                if (dx == 0 && dy == 0 && dz == -3) return b(49);
                return STONE;
            }
        });
        // 3: water above and to the east
        box(c, px + 20, cy, pz + 14, 9, new Gen() {
            public int[] at(int dx, int dy, int dz) {
                if (dx == 0 && dy == 0 && dz == 0) return AIR;
                if (dy >= 2 && dy <= 4) return b(9);
                if (dx >= 3 && dx <= 4) return b(9);
                return STONE;
            }
        });
        // 4: the chain
        box(c, px + 42, cy, pz + 14, 9, new Gen() {
            public int[] at(int dx, int dy, int dz) {
                if (dx == 0 && dy == 0 && dz == 0) return AIR;
                int m = Math.max(Math.abs(dx), Math.max(Math.abs(dy), Math.abs(dz)));
                if (m == 1) return b(46);
                if (dy == 0 && dz == 0 && dx >= 2 && dx <= 7) return dx >= 3 && dx <= 6 ? b(46) : AIR;
                if (dx == 0 && dy == 0 && dz == -3) return b(49);
                if (dx == 0 && dy == 0 && (dz == -4 || dz == -5)) return b(46);
                return STONE;
            }
        });
        // 5: the offset TNT in a random mix
        final java.util.Random r5 = new java.util.Random(2041);
        final int[] pal5 = {1, 3, 3, 12, 13, 4, 5, 20, 17, 18, 24, 82, 45, 2, 80, 87, 98, 1, 3, 12};
        box(c, px + 20, cy, pz + 36, 9, new Gen() {
            public int[] at(int dx, int dy, int dz) {
                int id = pal5[r5.nextInt(pal5.length)];
                if (Math.abs(dx) <= 1 && Math.abs(dy) <= 1 && Math.abs(dz) <= 1) return AIR;
                return b(id);
            }
        });
        // the flat sites: 24 TNTs (4 columns by 6 rows, 12 apart) on a plain dirt floor, one bowl each (the crater statistics)
        fill(c, px + 8, py - 8, pz - 96, px + 62, py - 1, pz - 21, 3);
        fill(c, px + 8, py, pz - 96, px + 62, py + 24, pz - 21, 0);
        // 6: the mix with tough blocks
        final java.util.Random r6 = new java.util.Random(2042);
        final int[] pal6 = {1, 1, 1, 1, 4, 24, 45, 98, 17, 35, 42, 49, 7, 9, 11, 5, 20, 102, 85, 47, 3, 12, 13, 1, 1, 4, 41};
        box(c, px + 42, cy, pz + 36, 9, new Gen() {
            public int[] at(int dx, int dy, int dz) {
                int id = pal6[r6.nextInt(pal6.length)];
                if (dx == 0 && dy == 0 && dz == 0) return AIR;
                return b(id);
            }
        });
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            build(c);
        }
        if (c.i == 5) {
            int cy = py + 10;
            tnt(c, px + 20 + 0.5, cy + 0.5, pz - 8 + 0.5, 20);
            tnt(c, px + 42 + 0.5, cy + 0.5, pz - 8 + 0.5, 20);
            tnt(c, px + 20 + 0.5, cy + 0.5, pz + 14 + 0.5, 20);
            tnt(c, px + 42 + 0.5, cy + 0.5, pz + 14 + 0.5, 25);
            tnt(c, px + 20 + 0.37, cy + 0.58, pz + 36 + 0.91, 20);
            tnt(c, px + 42 + 0.5, cy + 0.5, pz + 36 + 0.5, 30);
            for (int col = 0; col < 4; col++) {
                for (int row = 0; row < 6; row++) {
                    int sx = px + 16 + 12 * col, sz = pz - 27 - 12 * row;
                    tnt(c, sx + 0.5, py + 0.5, sz + 0.5, 20);
                    dumps.add(new int[]{sx - 6, py - 8, sz - 6, sx + 6, py + 3, sz + 6});
                }
            }
            // the natural terrain: buried 3 and 6 below the surface, on it, and three together
            int[][] nat = {{-30, -12, -3}, {-30, 22, 0}, {-48, 4, -6}, {-24, 40, -2}};
            for (int k = 0; k < nat.length; k++) {
                int x = px + nat[k][0], z = pz + nat[k][1];
                int sh = c.world.getSurfaceHeight(x, z);
                int y = sh + nat[k][2];
                tnt(c, x + 0.5, y + 0.5, z + 0.5, 20);
                if (k == 3) {
                    tnt(c, x + 1.5, y + 0.5, z + 0.5, 22);
                    tnt(c, x + 0.5, y - 1 + 0.5, z + 2.5, 24);
                }
                dumps.add(new int[]{x - 10, sh - 14, z - 10, x + 10, sh + 8, z + 10});
            }
        }
        if (c.i == 170) {
            for (int[] d : dumps) dump(c, d);
        }
    }
}
