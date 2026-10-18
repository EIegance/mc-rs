package oracle;

/**
 * Variant "b4qeat" (B4): a player eating (golden apples, always edible, 32 ticks each) changes dimension: the use of the item goes on in
 * the other world. An invulnerable player cannot eat ({@code canEat}), so the player is a survivor and takes the 80 portal ticks: the
 * client right-clicks an apple at 9, 42 and 75 (as each meal ends), the portal block is set at 5, the trip happens in the third meal.
 * Back in the overworld the client eats on.
 */
final class ScenarioB4qeat extends ScenarioB4q {
    boolean invul() {
        return false;
    }

    int portalTick() {
        return 5;
    }

    boolean owTick(Ctx c, int i) throws Exception {
        if (i == 3) held(c, 0, 322, 3, 0);
        if (i == 9 || i == 42 || i == 75) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, 322, 3, 0, 0.0F, 0.0F, 0.0F));
        return false;
    }
}
