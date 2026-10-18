package oracle;

/**
 * Variant "b4qwater" (B4): a player that touches an end portal block with its head in water (water physics for the rest of the tick,
 * then the End's platform): a water block over the player's cell at 3, an end portal block in it at 10 (in the overworld it needs no
 * force).
 */
final class ScenarioB4qwater extends ScenarioB4q {
    int portalTick() {
        return -1;
    }

    boolean owTick(Ctx c, int i) throws Exception {
        if (i == 3) put(c, 0, bx, by + 1, bz, 9, 0, 2);
        if (i == 10) put(c, 0, bx, by, bz, 119, 0, 2);
        return false;
    }
}
