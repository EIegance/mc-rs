package oracle;

import java.util.Random;

/**
 * Variant "firefuzz" (B2, fire and liquids): a 15 x 6 x 9 block of seeded random flammables and fuel - planks, logs, leaves,
 * wool, bookshelves, hay bales, coal blocks, carpet, TNT, netherrack, glass, stone, fences, doors-less - with lava, water, cactus,
 * sand and gravel mixed in; from tick 5 a random cell every few ticks gets fire, lava or water (a source put on a wall or a
 * floor), is cleared, or gets a block of the palette; at 150 it starts raining for 200 ticks and later a lightning bolt strikes the
 * area; items lie about, a pig and a few sheep stand in it. 600 ticks. The blocks of the box (cdelta), the packets and every
 * entity (burning mobs and items, primed TNT, falling sand, the drops of burnt blocks) are compared tick by tick.
 * {@code firefuzz2}: another seed, denser.
 */
class ScenarioFirefuzz extends EdgeBase {
    long seed() {
        return 6001L;
    }

    int ticks() {
        return 600;
    }

    int airPercent() {
        return 25;
    }

    int toggleEvery() {
        return 2;
    }

    Random rnd;

    int[] pick() {
        int r = rnd.nextInt(100);
        if (r < airPercent()) return new int[]{0, 0};
        r = rnd.nextInt(100);
        if (r < 14) return new int[]{5, rnd.nextInt(4)};
        if (r < 20) return new int[]{17, rnd.nextInt(4)};
        if (r < 30) return new int[]{18, rnd.nextInt(4)};
        if (r < 38) return new int[]{35, rnd.nextInt(16)};
        if (r < 42) return new int[]{47, 0};
        if (r < 46) return new int[]{170, 0};
        if (r < 49) return new int[]{173, 0};
        if (r < 53) return new int[]{171, rnd.nextInt(16)};
        if (r < 56) return new int[]{46, 0};
        if (r < 59) return new int[]{87, 0};
        if (r < 63) return new int[]{85, 0};
        if (r < 66) return new int[]{81, rnd.nextInt(3)};
        if (r < 69) return new int[]{12, 0};
        if (r < 72) return new int[]{13, 0};
        if (r < 76) return new int[]{11, 0};
        if (r < 80) return new int[]{9, 0};
        if (r < 84) return new int[]{20, 0};
        if (r < 88) return new int[]{1, 0};
        if (r < 91) return new int[]{44, rnd.nextInt(2) * 8};
        if (r < 94) return new int[]{53, rnd.nextInt(8)};
        return new int[]{3, 0};
    }

    @Override
    boolean poolStats() {
        return true;
    }

    void before(Ctx c) throws Exception {
        begin(c);
        int i = c.i;
        if (i == 1) rnd = new Random(seed());
        if (i == 2) {
            stage(c);
            for (int y = 0; y <= 5; y++) {
                for (int x = px - 7; x <= px + 7; x++) {
                    for (int z = pz + 1; z <= pz + 9; z++) {
                        int[] b = pick();
                        if (b[0] != 0 && y > 0 || (y == 0 && b[0] != 0 && b[0] != 11 && b[0] != 9)) put(c, x, py + y, z, b[0], b[1]);
                    }
                }
            }
        }
        if (i == 6) {
            // a pig and sheep among it, items on the ground
            for (int k = 0; k < 4; k++) {
                int x = px - 7 + rnd.nextInt(15), z = pz + 1 + rnd.nextInt(9);
                D157.place(c, k == 0 ? 90 : 91, x + 0.5, py + 6, z + 0.5, 90.0F * rnd.nextInt(4));
            }
        }
        if (i == 7) {
            for (int k = 0; k < 6; k++) {
                int x = px - 7 + rnd.nextInt(15), z = pz + 1 + rnd.nextInt(9);
                int[] it = {4, 280, 5, 12, 263};
                itemAt(c, x + 0.5, py + 6.3, z + 0.5, it[rnd.nextInt(it.length)], 1 + rnd.nextInt(5), 0);
            }
        }
        if (i >= 5 && i < ticks() - 8) {
            if (rnd.nextInt(toggleEvery()) == 0) {
                int x = px - 7 + rnd.nextInt(15), y = py + rnd.nextInt(6), z = pz + 1 + rnd.nextInt(9);
                int kind = rnd.nextInt(12);
                if (kind < 5) later(i, x, y, z, 51, 0);
                else if (kind < 6) later(i, x, y, z, 11, 0);
                else if (kind < 7) later(i, x, y, z, 9, 0);
                else if (kind < 9) later(i, x, y, z, 0, 0);
                else {
                    int[] b = pick();
                    later(i, x, y, z, b[0], b[1]);
                }
            }
        }
        runSched(c);
        if (i == 150) {
            c.world.getData().setRaining(true);
            c.world.getData().setRainTime(200);
            c.lines.add("wweather i:150 i:1 i:200");
        }
        if (i == 300) {
            // a lightning bolt on the middle of the area
            c.world.addGlobalEntity(new net.minecraft.entity.global.LightningBoltEntity(c.world, px + 0.5, py + 3, pz + 5.5));
            c.lines.add("wbolt i:300 d:" + hex(px + 0.5) + " d:" + hex(py + 3.0) + " d:" + hex(pz + 5.5));
        }
    }
}

/** Variant "firefuzz2": another seed, denser. */
final class ScenarioFirefuzz2 extends ScenarioFirefuzz {
    long seed() {
        return 6002L;
    }

    int airPercent() {
        return 12;
    }

    int toggleEvery() {
        return 1;
    }
}
