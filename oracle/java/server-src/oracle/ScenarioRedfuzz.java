package oracle;

/**
 * Variant "redfuzz" (B2, a seeded random redstone contraption): the pistfuzz generator with a palette of redstone components -
 * dust, torches (wall and floor), repeaters (every delay and direction), comparators (compare and subtract), lamps, levers,
 * buttons, pressure plates, note blocks, pistons of both kinds, chests and trapped chests (some with stacks: a comparator beside one
 * reads its fullness), hoppers, trapdoors, fence gates, redstone blocks - in a 15 x 3 x 9 block, toggled by random redstone
 * blocks, and items dropped on the plates and hoppers at tick 5 and every 100 ticks. {@code redfuzz2 .. redfuzz4}: other seeds
 * and densities.
 */
class ScenarioRedfuzz extends ScenarioPistfuzz {
    long seed() {
        return 5150L;
    }

    int ticks() {
        return 500;
    }

    int airPercent() {
        return 30;
    }

    int toggleEvery() {
        return 2;
    }

    int[] pick() {
        int r = rnd.nextInt(100);
        if (r < airPercent()) return new int[]{0, 0};
        r = rnd.nextInt(100);
        if (r < 9) return new int[]{1, 0};
        if (r < 21) return new int[]{55, 0};
        if (r < 26) return new int[]{rnd.nextBoolean() ? 75 : 76, 1 + rnd.nextInt(5)};
        if (r < 34) return new int[]{93, rnd.nextInt(16)};
        if (r < 42) return new int[]{149, rnd.nextInt(8)};
        if (r < 46) return new int[]{123, 0};
        if (r < 49) return new int[]{69, 1 + rnd.nextInt(6)};
        if (r < 52) return new int[]{77, 1 + rnd.nextInt(4)};
        if (r < 55) return new int[]{rnd.nextBoolean() ? 70 : 72, 0};
        if (r < 58) return new int[]{25, 0};
        if (r < 62) return new int[]{rnd.nextBoolean() ? 33 : 29, rnd.nextInt(6)};
        if (r < 66) return new int[]{rnd.nextBoolean() ? 54 : 146, 2 + rnd.nextInt(4)};
        if (r < 70) {
            int[] f = {0, 2, 3, 4, 5};
            return new int[]{154, f[rnd.nextInt(5)]};
        }
        if (r < 74) return new int[]{152, 0};
        if (r < 77) return new int[]{96, rnd.nextInt(16)};
        if (r < 80) return new int[]{107, rnd.nextInt(8)};
        if (r < 84) return new int[]{20, 0};
        if (r < 88) return new int[]{5, 0};
        return new int[]{1, 0};
    }

    void before(Ctx c) throws Exception {
        super.before(c);
        int i = c.i;
        if (i == 3) {
            // stacks in the chests: comparators read their fullness
            int[] it = {4, 280, 5, 12, 263, 296, 265, 13};
            for (int y = 0; y <= 2; y++) {
                for (int x = px - 7; x <= px + 7; x++) {
                    for (int z = pz + 1; z <= pz + 9; z++) {
                        int id = c.world.getBlock(x, py + y, z);
                        if (id == 54 || id == 146) {
                            int n = rnd.nextInt(8);
                            for (int k = 0; k < n; k++) chestItem(c, x, py + y, z, rnd.nextInt(27), it[rnd.nextInt(it.length)], 1 + rnd.nextInt(64), 0);
                        }
                    }
                }
            }
        }
        if (i == 5 || (i > 5 && i % 100 == 5)) {
            // items on the plates and over the hoppers, in the air above the contraption
            for (int k = 0; k < 6; k++) {
                int x = px - 7 + rnd.nextInt(15), z = pz + 1 + rnd.nextInt(9), y = py + rnd.nextInt(3);
                int[] t = {4, 280, 5, 12};
                itemAt(c, x + 0.5, y + 0.4, z + 0.5, t[rnd.nextInt(t.length)], 1 + rnd.nextInt(5), 0);
            }
        }
    }
}

/** Variant "redfuzz2": another seed, dense. */
final class ScenarioRedfuzz2 extends ScenarioRedfuzz {
    long seed() {
        return 5151L;
    }

    int airPercent() {
        return 15;
    }

    int toggleEvery() {
        return 1;
    }
}

/** Variant "redfuzz3": another seed, sparse, slow toggles. */
final class ScenarioRedfuzz3 extends ScenarioRedfuzz {
    long seed() {
        return 5152L;
    }

    int airPercent() {
        return 50;
    }

    int toggleEvery() {
        return 4;
    }

    int ticks() {
        return 600;
    }
}

/** Variant "redfuzz4": another seed, medium. */
final class ScenarioRedfuzz4 extends ScenarioRedfuzz {
    long seed() {
        return 5153L;
    }

    int airPercent() {
        return 25;
    }
}
