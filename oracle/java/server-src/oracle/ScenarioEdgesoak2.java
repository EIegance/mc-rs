package oracle;

/** Variant "edgesoak2": the long soak with another seed, a denser palette of mobs and boats, and 1200 ticks. */
final class ScenarioEdgesoak2 extends ScenarioEdgesoak {
    long seed() {
        return 4242L;
    }

    int ticks() {
        return 1200;
    }

    int nMobs() {
        return 6;
    }

    int nBoats() {
        return 5;
    }

    int toggleEvery() {
        return 1;
    }
}
