package oracle;

import java.util.Random;

/**
 * Variant "pistfuzz" (P14, a seeded random contraption): a block of 15 x 3 x 9 cells (x px-7..px+7, y py..py+2, z pz+1..pz+9) filled
 * at tick 2 with a random pick of pistons (both kinds, every facing), the four rail types (random shapes, some on carts), stone,
 * redstone blocks, dust, repeaters, torches, lamps, falling blocks, obsidian, glass, slabs and air. From tick 5 a
 * second random stream toggles redstone blocks in and out of random cells (1 to 6 ticks long) and now and then puts or breaks a
 * block, every change a {@code cartput} record (flags 3). The generator's Random is only the probe's: the port replays the
 * records. Subclasses {@code ScenarioPistfuzz2..} change the seed and the density. 300 ticks.
 */
class ScenarioPistfuzz extends EdgeBase {
    long seed() {
        return 1L;
    }

    /** Percent of the cells left air. */
    int airPercent() {
        return 40;
    }

    /** Average ticks between random toggles. */
    int toggleEvery() {
        return 2;
    }

    int ticks() {
        return 300;
    }

    int maxCarts() {
        return 6;
    }

    int cartVariant() {
        return rnd.nextInt(3) == 0 ? 1 : 0;
    }

    Random rnd;

    int[] pick() {
        int r = rnd.nextInt(100);
        if (r < airPercent()) return new int[]{0, 0};
        r = rnd.nextInt(100);
        if (r < 12) return new int[]{1, 0};
        if (r < 24) return new int[]{rnd.nextBoolean() ? 33 : 29, rnd.nextInt(6)};
        if (r < 29) return new int[]{66, rnd.nextInt(10)};
        if (r < 32) return new int[]{27, rnd.nextInt(6) | (rnd.nextBoolean() ? 8 : 0)};
        if (r < 34) return new int[]{28, rnd.nextInt(6)};
        if (r < 36) return new int[]{157, rnd.nextInt(6) | (rnd.nextBoolean() ? 8 : 0)};
        if (r < 42) return new int[]{152, 0};
        if (r < 50) return new int[]{55, 0};
        if (r < 53) return new int[]{93, rnd.nextInt(16)};
        if (r < 56) return new int[]{rnd.nextBoolean() ? 76 : 75, 5};
        if (r < 59) return new int[]{123, 0};
        if (r < 63) return new int[]{rnd.nextBoolean() ? 12 : 13, 0};
        if (r < 66) return new int[]{49, 0};
        if (r < 70) return new int[]{20, 0};
        if (r < 74) return new int[]{44, rnd.nextInt(2) * 8};
        if (r < 78) return new int[]{35, rnd.nextInt(16)};
        if (r < 82) return new int[]{3, 0};
        if (r < 85) return new int[]{5, 0};
        if (r < 88) return new int[]{rnd.nextBoolean() ? 69 : 77, rnd.nextInt(8)};
        if (r < 91) return new int[]{rnd.nextBoolean() ? 29 : 33, rnd.nextInt(6) | 8};
        return new int[]{1, 0};
    }

    void before(Ctx c) throws Exception {
        begin(c);
        int i = c.i;
        if (i == 1) rnd = new Random(seed());
        if (i == 2) {
            stage(c);
            for (int y = 0; y <= 2; y++) {
                for (int x = px - 7; x <= px + 7; x++) {
                    for (int z = pz + 1; z <= pz + 9; z++) {
                        int[] b = pick();
                        if (b[0] != 0) put(c, x, py + y, z, b[0], b[1]);
                    }
                }
            }
        }
        if (i == 4) {
            // a few minecarts on the rails of the bottom layer
            int n = 0;
            for (int x = px - 7; x <= px + 7 && n < maxCarts(); x++) {
                for (int z = pz + 1; z <= pz + 9 && n < maxCarts(); z++) {
                    int id = c.world.getBlock(x, py, z);
                    if ((id == 66 || id == 27 || id == 28 || id == 157) && rnd.nextInt(4) == 0) {
                        cart(c, cartVariant(), x + 0.5, py, z + 0.5);
                        n++;
                    }
                }
            }
        }
        if (i >= 5 && i < ticks() - 8) {
            // the toggles: every `toggleEvery` ticks on average
            if (rnd.nextInt(toggleEvery()) == 0) {
                int x = px - 7 + rnd.nextInt(15), y = py + rnd.nextInt(3), z = pz + 1 + rnd.nextInt(9);
                int kind = rnd.nextInt(10);
                if (kind < 7) {
                    later(i, x, y, z, 152, 0);
                    later(i + 1 + rnd.nextInt(6), x, y, z, 0, 0);
                } else if (kind < 9) {
                    int[] b = pick();
                    later(i, x, y, z, b[0], b[1]);
                } else {
                    later(i, x, y, z, 0, 0);
                }
            }
        }
        runSched(c);
    }
}

/** Variant "pistfuzz2": another seed, sparser (more air, slower toggles). */
final class ScenarioPistfuzz2 extends ScenarioPistfuzz {
    long seed() {
        return 22L;
    }

    int airPercent() {
        return 55;
    }

    int toggleEvery() {
        return 3;
    }
}

/** Variant "pistfuzz3": another seed, dense. */
final class ScenarioPistfuzz3 extends ScenarioPistfuzz {
    long seed() {
        return 333L;
    }

    int airPercent() {
        return 25;
    }

    int toggleEvery() {
        return 1;
    }
}

/** Variant "pistfuzz4": another seed, medium, long (600 ticks). */
final class ScenarioPistfuzz4 extends ScenarioPistfuzz {
    long seed() {
        return 4444L;
    }

    int airPercent() {
        return 45;
    }

    int ticks() {
        return 600;
    }
}
