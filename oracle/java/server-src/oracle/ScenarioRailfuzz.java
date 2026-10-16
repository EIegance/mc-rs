package oracle;

/**
 * Variant "railfuzz" (P14): the pistfuzz generator with a palette of rails (all four kinds, every shape) and pistons, up to twelve
 * minecarts (rideable, chest, furnace, hopper) and redstone blocks switching powered rails and pistons. 400 ticks.
 */
class ScenarioRailfuzz extends ScenarioPistfuzz {
    long seed() {
        return 5L;
    }

    int ticks() {
        return 400;
    }

    int maxCarts() {
        return 12;
    }

    int cartVariant() {
        int[] v = {0, 0, 1, 2, 5};
        return v[rnd.nextInt(v.length)];
    }

    int[] pick() {
        int r = rnd.nextInt(100);
        if (r < 45) {
            int k = rnd.nextInt(10);
            if (k < 5) return new int[]{66, rnd.nextInt(10)};
            if (k < 7) return new int[]{27, rnd.nextInt(6) | (rnd.nextBoolean() ? 8 : 0)};
            if (k < 9) return new int[]{28, rnd.nextInt(6)};
            return new int[]{157, rnd.nextInt(6) | (rnd.nextBoolean() ? 8 : 0)};
        }
        if (r < 58) return new int[]{1, 0};
        if (r < 66) return new int[]{rnd.nextBoolean() ? 33 : 29, rnd.nextInt(6)};
        if (r < 72) return new int[]{152, 0};
        if (r < 76) return new int[]{55, 0};
        return new int[]{0, 0};
    }
}

/** Variant "railfuzz2": another seed. */
final class ScenarioRailfuzz2 extends ScenarioRailfuzz {
    long seed() {
        return 55L;
    }

    int toggleEvery() {
        return 3;
    }
}

/** Variant "railfuzz3": another seed, long. */
final class ScenarioRailfuzz3 extends ScenarioRailfuzz {
    long seed() {
        return 555L;
    }

    int ticks() {
        return 800;
    }
}
