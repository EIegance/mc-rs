package oracle;

import java.util.Random;

/**
 * Variant "railwalk" (P14, rail shapes): ten random walks of rails over a 15 x 5 x 9 area - each step ahead, left, right, up or down
 * (a slope needs its stone column, which is put) - of plain, powered, detector and activator rails, put one by one so every
 * rail's shape follows its neighbours as it is added; then, from tick 5, random rails are broken and put again, redstone blocks
 * come and go under the powered ones, carts are put on rails. Blocks and carts are compared every tick. Seeds {@code railwalk2},
 * {@code railwalk3}. 300 ticks.
 */
class ScenarioRailwalk extends ScenarioPistfuzz {
    long seed() {
        return 17L;
    }

    int ticks() {
        return 300;
    }

    int maxCarts() {
        return 8;
    }

    int railKind() {
        int r = rnd.nextInt(10);
        return r < 5 ? 66 : r < 7 ? 27 : r < 8 ? 28 : 157;
    }

    void before(Ctx c) throws Exception {
        begin(c);
        int i = c.i;
        if (i == 1) rnd = new Random(seed());
        if (i == 2) {
            stage(c);
            for (int w = 0; w < 10; w++) {
                int x = px - 7 + rnd.nextInt(15), y = py + rnd.nextInt(3), z = pz + 1 + rnd.nextInt(9);
                int dir = rnd.nextInt(4);
                int[] dx = {1, 0, -1, 0}, dz = {0, 1, 0, -1};
                for (int step = 0; step < 14; step++) {
                    if (x < px - 8 || x > px + 8 || z < pz + 1 || z > pz + 9 || y < py || y > py + 5) break;
                    for (int yy = py; yy < y; yy++) put(c, x, yy, z, 1, 0);
                    put(c, x, y, z, railKind(), rnd.nextInt(4) == 0 ? 8 + rnd.nextInt(2) : 0);
                    int m = rnd.nextInt(10);
                    if (m == 0) dir = (dir + 1) % 4;
                    else if (m == 1) dir = (dir + 3) % 4;
                    else if (m == 2) y++;
                    else if (m == 3) y--;
                    x += dx[dir];
                    z += dz[dir];
                }
            }
        }
        if (i == 4) {
            int n = 0;
            for (int x = px - 8; x <= px + 8 && n < maxCarts(); x++) {
                for (int z = pz + 1; z <= pz + 9 && n < maxCarts(); z++) {
                    for (int y = py; y <= py + 5 && n < maxCarts(); y++) {
                        int id = c.world.getBlock(x, y, z);
                        if ((id == 66 || id == 27 || id == 28 || id == 157) && rnd.nextInt(5) == 0) {
                            cart(c, rnd.nextInt(4) == 0 ? 1 : 0, x + 0.5, y, z + 0.5);
                            n++;
                        }
                    }
                }
            }
        }
        if (i >= 5 && i < ticks() - 8 && rnd.nextInt(2) == 0) {
            int x = px - 8 + rnd.nextInt(17), y = py + rnd.nextInt(6), z = pz + 1 + rnd.nextInt(9);
            int kind = rnd.nextInt(10);
            if (kind < 3) {
                later(i, x, y, z, 0, 0);
            } else if (kind < 6) {
                later(i, x, y, z, railKind(), 0);
            } else if (kind < 9) {
                later(i, x, y - 1, z, 152, 0);
                later(i + 2 + rnd.nextInt(8), x, y - 1, z, 1, 0);
            } else {
                later(i, x, y, z, 1, 0);
            }
        }
        runSched(c);
    }
}

/** Variant "railwalk2": another seed. */
final class ScenarioRailwalk2 extends ScenarioRailwalk {
    long seed() {
        return 171L;
    }
}

/** Variant "railwalk3": another seed, long. */
final class ScenarioRailwalk3 extends ScenarioRailwalk {
    long seed() {
        return 1717L;
    }

    int ticks() {
        return 600;
    }
}
