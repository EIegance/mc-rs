package oracle;

/**
 * Variant "b4qleash" (B4): a player that holds a leashed cow changes dimension: the cow stays in the overworld with the player as its
 * leash holder, which is in the Nether now (its coordinates divided by 8): the leash breaks ({@code updateLeash}: more than 10 blocks).
 * The client uses a lead on a cow beside it at 8, the portal block is set at 12.
 */
final class ScenarioB4qleash extends ScenarioB4q {
    int cow = -1;

    boolean owTick(Ctx c, int i) throws Exception {
        if (i == 3) {
            cow = ent(c, 0, 92, bx + 1.5, by, bz + 0.5, 0, 0, 0, 0).networkId;
            held(c, 0, 420, 2, 0);
        }
        if (i == 8) interact(c, cow, 0);
        return false;
    }
}
