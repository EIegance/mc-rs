package oracle;

/**
 * Variant "hazfuzz" (P14 / P16, pistons pushing living and non-living things into hazards): the pistfuzz generator with pistons,
 * stone, redstone blocks, cactus, fire, lava, water and glass, and entities in the area: boats, minecarts on a few rails, mobs
 * (pigs, cows, sheep, chickens; tick 6), items on the ground and in the air (tick 5). Entities are pushed along by the moving
 * blocks (and hurt, burnt, put out, carried into the water). 300 ticks. Seeds and mixes: {@code hazfuzz2 .. hazfuzz6}.
 */
class ScenarioHazfuzz extends ScenarioPistfuzz {
    long seed() {
        return 31L;
    }

    int maxCarts() {
        return 3;
    }

    int nMobs() {
        return 5;
    }

    int nBoats() {
        return 6;
    }

    int nItems() {
        return 8;
    }

    int[] mobKinds() {
        return new int[]{90, 92};
    }

    int[] pick() {
        int r = rnd.nextInt(100);
        if (r < 38) return new int[]{0, 0};
        if (r < 48) return new int[]{1, 0};
        if (r < 62) return new int[]{rnd.nextBoolean() ? 33 : 29, rnd.nextInt(6)};
        if (r < 68) return new int[]{81, rnd.nextInt(3)};
        if (r < 72) return new int[]{51, 0};
        if (r < 76) return new int[]{11, 0};
        if (r < 82) return new int[]{9, 0};
        if (r < 87) return new int[]{152, 0};
        if (r < 90) return new int[]{20, 0};
        if (r < 93) return new int[]{66, rnd.nextInt(10)};
        return new int[]{12, 0};
    }

    void before(Ctx c) throws Exception {
        if (c.i == 6) {
            int[] kinds = mobKinds();
            for (int k = 0; k < nMobs(); k++) {
                int x = px - 7 + rnd.nextInt(15), z = pz + 1 + rnd.nextInt(9);
                D157.place(c, kinds[rnd.nextInt(kinds.length)], x + 0.5, py, z + 0.5, 90.0F * rnd.nextInt(4));
            }
        }
        super.before(c);
        if (c.i == 5) {
            for (int k = 0; k < nItems(); k++) {
                int x = px - 7 + rnd.nextInt(15), z = pz + 1 + rnd.nextInt(9), y = py + rnd.nextInt(3);
                int[] it = {4, 280, 5, 276, 12, 332};
                itemAt(c, x + 0.5, y + 0.3, z + 0.5, it[rnd.nextInt(it.length)], 1 + rnd.nextInt(5), 0);
            }
            for (int k = 0; k < nBoats(); k++) {
                int x = px - 7 + rnd.nextInt(15), z = pz + 1 + rnd.nextInt(9), y = py + rnd.nextInt(3);
                boat(c, x + 0.5, y + 1.0, z + 0.5);
            }
        }
    }
}

/** Variant "hazfuzz2": another seed. */
final class ScenarioHazfuzz2 extends ScenarioHazfuzz {
    long seed() {
        return 313L;
    }

    int toggleEvery() {
        return 3;
    }
}

/** Variant "hazfuzz3": another seed, long. */
final class ScenarioHazfuzz3 extends ScenarioHazfuzz {
    long seed() {
        return 3131L;
    }

    int ticks() {
        return 600;
    }
}

/** Variant "hazfuzz4": many mobs of four kinds. */
final class ScenarioHazfuzz4 extends ScenarioHazfuzz {
    long seed() {
        return 41L;
    }

    int nMobs() {
        return 14;
    }

    int nBoats() {
        return 2;
    }

    int[] mobKinds() {
        return new int[]{90, 91, 92, 93};
    }

    int ticks() {
        return 500;
    }
}

/** Variant "hazfuzz5": many items. */
final class ScenarioHazfuzz5 extends ScenarioHazfuzz {
    long seed() {
        return 51L;
    }

    int nMobs() {
        return 1;
    }

    int nItems() {
        return 30;
    }

    int toggleEvery() {
        return 1;
    }

    int ticks() {
        return 500;
    }
}

/** Variant "hazfuzz6": many boats and minecarts. */
final class ScenarioHazfuzz6 extends ScenarioHazfuzz {
    long seed() {
        return 61L;
    }

    int nBoats() {
        return 18;
    }

    int maxCarts() {
        return 8;
    }

    int ticks() {
        return 500;
    }
}
