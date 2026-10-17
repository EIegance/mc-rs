package oracle;

import java.util.Random;

/**
 * Variant "bordersoak" (B2, chunk borders): a contraption centred on the corner of four chunks (x = BX, z = BZ, both multiples of
 * 16, the first corner east of the player: BX >= px + 13), compared tick by tick (cdelta box 25 x 10 x 17, estate, enbt, packets):
 * <ul>
 * <li>lane A: a chest over a line of hoppers along x (BX-8 .. BX+5) feeding a chest on the other side of the x border;
 * <li>lane B: the same along z at x = BX+8 (over the z border);
 * <li>lane C: a rail line along z at x = BX+5 (powered rails) with a hopper cart, a chest cart and a rideable cart pushed along, and
 *     items on the rails; lane D: rails along x at z = BZ-4 (x BX-11 .. BX+3) with carts crossing the x border;
 * <li>a repeater ring (clock) at the x border: a sticky piston facing east pushes a row of blocks across the border (and pulls
 *     the first one back), a piston facing west on the far side of the ring;
 * <li>sand / gravel columns dropped on both sides of the border, water and lava sources on both sides of it (waves at 30, 450,
 *     900), and a seeded random contraption (pistons both ways, rails, hoppers, chests, sand, gravel, water, lava, cactus,
 *     redstone blocks toggled on and off) over the z band BZ+2 .. BZ+7 and, sparser, BZ-8 .. BZ-7;
 * <li>waves of mobs, items, boats and minecarts every 300 ticks.
 * </ul>
 */
class ScenarioBordersoak extends EdgeBase {
    long seed() {
        return 1606L;
    }

    int ticks() {
        return 1200;
    }

    int airPercent() {
        return 50;
    }

    int toggleEvery() {
        return 1;
    }

    Random rnd;
    /** The corner. */
    int BX, BZ;
    boolean[][][] taken;

    /** The tick the scenario's own clock starts after (its tick 1 is iteration {@code t0() + 1}). */
    int t0() {
        return 0;
    }

    /** Whether the area is out of the player's reach at this iteration (its chunks unloaded): nothing may touch them. */
    boolean away(Ctx c) {
        return false;
    }

    /** Sets {@code px, py, pz} (the floor level) and the corner {@code BX, BZ}: the first corner east of the player. */
    void corner(Ctx c) {
        px = net.minecraft.util.math.MathHelper.floor(c.p.x);
        py = net.minecraft.util.math.MathHelper.floor(c.p.y);
        pz = net.minecraft.util.math.MathHelper.floor(c.p.z);
        BX = ((px + 13 + 15) >> 4) << 4;
        BZ = ((pz + 8) >> 4) << 4;
    }

    /** The usual start of every iteration (the scenario's clock): the client standing still, the box at its tick 1, the deltas. */
    void begin(Ctx c) throws Exception {
        standStill(c);
        if (c.i == t0() + 1) box(c);
        if (c.i >= t0() + 2) cdelta(c);
    }

    /** Iteration 1: the corner and the box around it (x BX-12 .. BX+12, y py-2 .. py+7, z BZ-8 .. BZ+8). */
    void box(Ctx c) {
        corner(c);
        bx0 = BX - 12;
        bx1 = BX + 12;
        by0 = py - 2;
        by1 = py + 7;
        bz0 = BZ - 8;
        bz1 = BZ + 8;
        bw = bx1 - bx0 + 1;
        bh = by1 - by0 + 1;
        bd = bz1 - bz0 + 1;
        prev = new int[bw * bh * bd];
        snapshot(c, false);
        c.lines.add("cbox i:" + bx0 + " i:" + by0 + " i:" + bz0 + " i:" + bx1 + " i:" + by1 + " i:" + bz1 + " i:" + c.i);
        taken = new boolean[bw][3][bd];
    }

    void mark(int x, int y, int z) {
        taken[x - bx0][y - py][z - bz0] = true;
    }

    /** A block of the designed part (the fuzz leaves the cell alone). */
    void design(Ctx c, int x, int y, int z, int id, int meta) {
        put(c, x, y, z, id, meta);
        if (y - py >= 0 && y - py < 3) mark(x, y, z);
    }

    int[] pick() {
        int r = rnd.nextInt(100);
        if (r < airPercent()) return new int[]{0, 0};
        r = rnd.nextInt(100);
        if (r < 10) return new int[]{1, 0};
        if (r < 22) return new int[]{rnd.nextBoolean() ? 33 : 29, rnd.nextInt(6)};
        if (r < 27) return new int[]{66, rnd.nextInt(10)};
        if (r < 29) return new int[]{27, rnd.nextInt(6) | (rnd.nextBoolean() ? 8 : 0)};
        if (r < 30) return new int[]{28, rnd.nextInt(6)};
        if (r < 31) return new int[]{157, rnd.nextInt(6) | (rnd.nextBoolean() ? 8 : 0)};
        if (r < 37) return new int[]{152, 0};
        if (r < 43) return new int[]{55, 0};
        if (r < 45) return new int[]{93, rnd.nextInt(16)};
        if (r < 47) return new int[]{rnd.nextBoolean() ? 76 : 75, 5};
        if (r < 53) {
            int[] f = {0, 2, 3, 4, 5};
            return new int[]{154, f[rnd.nextInt(5)]};
        }
        if (r < 57) return new int[]{54, 2 + rnd.nextInt(4)};
        if (r < 63) return new int[]{rnd.nextBoolean() ? 12 : 13, 0};
        if (r < 66) return new int[]{9, 0};
        if (r < 68) return new int[]{11, 0};
        if (r < 71) return new int[]{81, rnd.nextInt(3)};
        if (r < 75) return new int[]{20, 0};
        if (r < 79) return new int[]{44, rnd.nextInt(2) * 8};
        if (r < 83) return new int[]{35, rnd.nextInt(16)};
        if (r < 86) return new int[]{5, 0};
        if (r < 88) return new int[]{123, 0};
        if (r < 90) return new int[]{49, 0};
        return new int[]{1, 0};
    }

    void ring(Ctx c, int x0, int z0, int start) {
        // the repeater ring of edgesoak (x0 .. x0+3 by z0 .. z0+2); east: dust, a piston facing east; west: dust, a sticky piston
        for (int x = 0; x <= 3; x++) {
            design(c, x0 + x, py, z0, 55, 0);
            design(c, x0 + x, py, z0 + 2, 55, 0);
        }
        design(c, x0, py, z0 + 1, 55, 0);
        design(c, x0 + 3, py, z0 + 1, 55, 0);
        design(c, x0 + 1, py, z0, 93, 3 | 4);
        design(c, x0 + 2, py, z0 + 2, 93, 1 | 8);
        design(c, x0 + 4, py, z0 + 1, 55, 0);
        design(c, x0 + 5, py, z0 + 1, 29, 5);
        design(c, x0 - 1, py, z0 + 1, 55, 0);
        design(c, x0 - 2, py, z0 + 1, 33, 4);
        design(c, x0 - 3, py, z0 + 1, 1, 0);
        // the row the sticky piston pushes across the border: stone, glass, wool, planks, a slab, a sand block
        int[] row = {1, 20, 35, 5, 44, 12};
        for (int k = 0; k < row.length; k++) design(c, x0 + 6 + k, py, z0 + 1, row[k], 0);
        int[] at = {start, 400 + start, 900 + start};
        for (int t : at) {
            later(t0() + t, x0 - 1, py, z0, 152, 0);
            later(t0() + t + 2, x0 - 1, py, z0, 0, 0);
        }
    }

    void build(Ctx c) {
        stageArea(c);
        // lane A: chest over the first hopper, hoppers facing east, a chest at the end
        design(c, BX - 9, py + 1, BZ - 6, 54, 2);
        for (int x = BX - 9; x <= BX + 3; x++) design(c, x, py, BZ - 6, 154, 5);
        design(c, BX + 4, py, BZ - 6, 54, 2);
        // lane B: chest over the first hopper, hoppers facing south, a chest at the end
        design(c, BX + 8, py + 1, BZ - 7, 54, 2);
        for (int z = BZ - 7; z <= BZ + 6; z++) design(c, BX + 8, py, z, 154, 3);
        design(c, BX + 8, py, BZ + 7, 54, 2);
        // lane C: rails along z at x = BX+5, a powered rail at both ends of each stretch
        for (int z = BZ - 7; z <= BZ + 7; z++) {
            boolean powered = z == BZ - 7 || z == BZ - 3 || z == BZ + 1 || z == BZ + 5;
            design(c, BX + 5, py, z, powered ? 27 : 66, powered ? 8 : 0);
        }
        design(c, BX + 5, py, BZ + 8, 1, 0);
        // lane D: rails along x at z = BZ-4, powered at BX-11, BX-5, BX+1
        for (int x = BX - 11; x <= BX + 3; x++) {
            boolean powered = x == BX - 11 || x == BX - 5 || x == BX + 1;
            design(c, x, py, BZ - 4, powered ? 27 : 66, powered ? 9 : 1);
        }
        design(c, BX + 4, py, BZ - 4, 1, 0);
        // the ring, a stone wall between it and the lanes
        ring(c, BX - 8, BZ - 2, 10);
        // the random contraption on the two z bands (the designed cells are left alone)
        for (int y = 0; y <= 2; y++) {
            for (int x = BX - 11; x <= BX + 11; x++) {
                for (int z = BZ - 8; z <= BZ + 7; z++) {
                    boolean band = z >= BZ + 2 || z <= BZ - 7;
                    if (!band || taken[x - bx0][y][z - bz0]) continue;
                    int[] b = pick();
                    if (b[0] != 0) put(c, x, py + y, z, b[0], b[1]);
                }
            }
        }
    }

    /** The stage: air py .. py+6 and a stone floor over the whole box area. */
    void stageArea(Ctx c) {
        fill(c, bx0, py, bz0, bx1, py + 6, bz1, 0);
        fill(c, bx0, py - 1, bz0, bx1, py - 1, bz1, 1);
    }

    int rx() {
        return BX - 11 + rnd.nextInt(23);
    }

    int rz() {
        return BZ + 2 + rnd.nextInt(6);
    }

    void before(Ctx c) throws Exception {
        begin(c);
        int i = c.i - t0();
        if (i == 1) rnd = new Random(seed());
        if (i == 2) {
            // (the player has stood still since tick 1)
            build(c);
        }
        // the waves: mobs first (the stage driver replays a tick's mobs before its block edits)
        if (i >= 100 && i % 300 == 100 && !away(c)) {
            int[] kinds = {90, 91, 92, 93};
            for (int k = 0; k < 5; k++) {
                D157.place(c, kinds[rnd.nextInt(kinds.length)], rx() + 0.5, py, rz() + 0.5, 90.0F * rnd.nextInt(4));
            }
        }
        if (i == 3) {
            // the contents of the chests at the heads of the lanes, redstone blocks under the powered rails
            int[] it = {4, 280, 5, 12, 263, 296, 265, 13};
            for (int s = 0; s < 14; s++) chestItem(c, BX - 9, py + 1, BZ - 6, s, it[s % it.length], 20 + 3 * s, 0);
            for (int s = 0; s < 14; s++) chestItem(c, BX + 8, py + 1, BZ - 7, s, it[(s + 3) % it.length], 16 + 5 * s, 0);
            power(c, BX + 5, py - 1, BZ - 7);
            power(c, BX + 5, py - 1, BZ - 3);
            power(c, BX + 5, py - 1, BZ + 1);
            power(c, BX + 5, py - 1, BZ + 5);
            power(c, BX - 11, py - 1, BZ - 4);
            power(c, BX - 5, py - 1, BZ - 4);
            power(c, BX + 1, py - 1, BZ - 4);
        }
        if (i == 5) {
            // carts: lane C (hopper cart, chest cart, rideable) and lane D (hopper cart, rideable)
            cart(c, 5, BX + 5.5, py, BZ - 6.5);
            cart(c, 1, BX + 5.5, py, BZ - 2.5);
            cart(c, 0, BX + 5.5, py, BZ + 2.5);
            cart(c, 5, BX - 9.5, py, BZ - 3.5);
            cart(c, 0, BX - 3.5, py, BZ - 3.5);
        }
        if (i == 6) {
            for (int k = 0; k < 5; k++) {
                int id = cartId(c, k);
                if (id >= 0) {
                    boolean z = k < 3;
                    velocity(c, id, z ? 0.0 : 0.35, 0.0, z ? 0.35 : 0.0);
                }
            }
        }
        if (i == 8) {
            // items on the rails: the hopper carts collect them
            for (int z = BZ - 6; z <= BZ + 6; z += 3) itemAt(c, BX + 5.5, py + 0.2, z + 0.5, 4, 5, 0);
            for (int x = BX - 8; x <= BX + 2; x += 3) itemAt(c, x + 0.5, py + 0.2, BZ - 3.5, 280, 3, 0);
        }
        // sand and gravel columns on both sides of the border, water and lava sources on both sides of it
        if ((i == 30 || i == 450 || i == 900) && !away(c)) {
            int dz = i == 30 ? 0 : (i == 450 ? 2 : 4);
            for (int h = 0; h < 3; h++) {
                laterNow(c, BX - 1, py + 3 + h, BZ + 3 + dz % 5, h == 1 ? 13 : 12, 0);
                laterNow(c, BX, py + 3 + h, BZ + 4 + dz % 4, h == 1 ? 12 : 13, 0);
            }
            laterNow(c, BX - 3, py + 3, BZ + 3 + dz % 3, 9, 0);
            laterNow(c, BX + 3, py + 3, BZ + 5 - dz % 3, 11, 0);
            laterNow(c, BX + 2, py + 3, BZ + 3 + dz % 3, 9, 0);
            laterNow(c, BX - 2, py + 3, BZ + 5 - dz % 3, 11, 0);
        }
        // the random toggles (redstone blocks in and out, now and then a block put or broken) over the bands
        if (i >= 5 && i < ticks() - 8) {
            if (rnd.nextInt(toggleEvery()) == 0) {
                int x = rx(), y = py + rnd.nextInt(3), z = rnd.nextInt(4) == 0 ? BZ - 8 + rnd.nextInt(2) : rz();
                int kind = rnd.nextInt(10);
                if (kind < 7) {
                    later(c.i, x, y, z, 152, 0);
                    later(c.i + 1 + rnd.nextInt(6), x, y, z, 0, 0);
                } else if (kind < 9) {
                    int[] b = pick();
                    later(c.i, x, y, z, b[0], b[1]);
                } else {
                    later(c.i, x, y, z, 0, 0);
                }
            }
        }
        runSched(c);
        // a wave every 300 ticks: items, minecarts on the rails there, boats
        if (i >= 200 && i % 300 == 200 && !away(c)) {
            for (int k = 0; k < 5; k++) {
                int x = rx(), z = rz(), y = py + rnd.nextInt(3);
                int[] it = {4, 280, 5, 276, 12, 332};
                itemAt(c, x + 0.5, y + 0.3, z + 0.5, it[rnd.nextInt(it.length)], 1 + rnd.nextInt(5), 0);
            }
            int n = 0;
            for (int x = BX - 11; x <= BX + 11 && n < 2; x++) {
                for (int z = BZ + 2; z <= BZ + 7 && n < 2; z++) {
                    int id = c.world.getBlock(x, py, z);
                    if ((id == 66 || id == 27 || id == 28 || id == 157) && rnd.nextInt(3) == 0) {
                        cart(c, rnd.nextInt(3) == 0 ? 5 : (rnd.nextBoolean() ? 1 : 0), x + 0.5, py, z + 0.5);
                        n++;
                    }
                }
            }
            // (the lane carts reappear on their lanes when they ran off)
            cart(c, 5, BX + 5.5, py, BZ - 6.5);
            for (int k = 0; k < 3; k++) {
                int x = rx(), z = rz(), y = py + rnd.nextInt(3);
                boat(c, x + 0.5, y + 1.0, z + 0.5);
            }
        }
    }

    /** A block put at this tick (flags 3, replayed with the other edits in file order). */
    void laterNow(Ctx c, int x, int y, int z, int id, int meta) {
        cartPut(c, x, y, z, id, meta, 3);
    }
}

/** Variant "bordersoak2": another seed, a denser random contraption with a toggle every tick. */
final class ScenarioBordersoak2 extends ScenarioBordersoak {
    long seed() {
        return 8088L;
    }

    int airPercent() {
        return 35;
    }
}
