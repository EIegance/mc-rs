package oracle;

/**
 * Variant "portal2p" (D156): the "portal" scenario with a second player, who joins at 40 and stands in the overworld while
 * the first one goes through the portal, stays in the Nether and comes back twice: what the second player is sent (the first
 * one's entity removed from its trackers and added again, the time syncs, the chat). The first player gets a status effect at
 * tick 50, which the server sends again at each change of dimension.
 */
final class ScenarioPortal2p extends ScenarioPortal {
    boolean secondPlayer() {
        return true;
    }

    void before(Ctx c) throws Exception {
        // a status effect on the traveller (fire resistance, 3600 ticks): resent at every change of dimension
        if (c.i == 50) c.p.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(12, 3600, 0));
        super.before(c);
    }
}
