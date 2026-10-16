package oracle;

/**
 * Variant "boatfuzz" (P16): the pistfuzz generator with a palette of pistons, stone, glass, slabs, water and redstone blocks, and
 * boats (one to two blocks up in the air or on the cells), minecarts on rails, pigs and cows put in the area at tick 4: the boats
 * float, sink, get carried and crushed by the pistons and pushed by the animals. 400 ticks. Seeds {@code boatfuzz2} and
 * {@code boatfuzz3}.
 */
class ScenarioBoatfuzz extends ScenarioPistfuzz {
    long seed() {
        return 9L;
    }

    int ticks() {
        return 400;
    }

    int[] pick() {
        int r = rnd.nextInt(100);
        if (r < 40) return new int[]{0, 0};
        if (r < 52) return new int[]{1, 0};
        if (r < 62) return new int[]{rnd.nextBoolean() ? 33 : 29, rnd.nextInt(6)};
        if (r < 72) return new int[]{9, 0};
        if (r < 76) return new int[]{8, rnd.nextInt(3)};
        if (r < 82) return new int[]{20, 0};
        if (r < 87) return new int[]{44, rnd.nextInt(2) * 8};
        if (r < 92) return new int[]{152, 0};
        if (r < 95) return new int[]{66, rnd.nextInt(10)};
        return new int[]{3, 0};
    }

    void before(Ctx c) throws Exception {
        // (the stage driver replays the mobs of a tick before the block edits and the boats after them: the same order here)
        if (c.i == 6) {
            for (int k = 0; k < 4; k++) {
                int x = px - 7 + rnd.nextInt(15), z = pz + 1 + rnd.nextInt(9);
                D157.place(c, rnd.nextBoolean() ? 90 : 92, x + 0.5, py, z + 0.5, 90.0F * rnd.nextInt(4));
            }
        }
        super.before(c);
        if (c.i == 5) {
            for (int k = 0; k < 10; k++) {
                int x = px - 7 + rnd.nextInt(15), z = pz + 1 + rnd.nextInt(9), y = py + rnd.nextInt(3);
                boat(c, x + 0.5, y + 1.0, z + 0.5);
            }
        }
    }
}

/** Variant "boatfuzz2": another seed. */
final class ScenarioBoatfuzz2 extends ScenarioBoatfuzz {
    long seed() {
        return 99L;
    }

    int toggleEvery() {
        return 3;
    }
}

/** Variant "boatfuzz3": another seed, long. */
final class ScenarioBoatfuzz3 extends ScenarioBoatfuzz {
    long seed() {
        return 999L;
    }

    int ticks() {
        return 800;
    }
}
