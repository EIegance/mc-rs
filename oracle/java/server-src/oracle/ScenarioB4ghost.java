package oracle;

/**
 * Variant "b4ghost" (B4): zombies hunting a survival player that waits (80 ticks) in a lone nether portal block. One zombie is made in
 * the portal's cell and crosses at once: it arrives in the Nether with the player (still in the overworld, the same Java object) as its
 * target; one stands 4 blocks away and stays in the overworld, its target leaves the world with the player (the object is alive, in the
 * Nether, at the scaled coordinates). Then the player follows and the way back is walked (see {@link ScenarioB4q}).
 */
final class ScenarioB4ghost extends ScenarioB4q {
    boolean invul() {
        return false;
    }

    int portalTick() {
        return 5;
    }

    boolean owTick(Ctx c, int i) throws Exception {
        if (i == 6) {
            ent(c, 0, 54, bx + 0.5, by, bz + 0.5, 0.0, 0.0, 0.0, 0);
            ent(c, 0, 54, bx + 4.5, by, bz + 0.5, 0.0, 0.0, 0.0, 0);
        }
        return false;
    }
}
