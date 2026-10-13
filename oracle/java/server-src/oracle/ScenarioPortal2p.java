package oracle;

/**
 * Variant "portal2p" (D156): the "portal" scenario with a second player, who joins at 40 and stands in the overworld while
 * the first one goes through the portal, stays in the Nether and comes back twice: what the second player is sent (the first
 * one's entity removed from its trackers and added again, the time syncs, the chat).
 */
final class ScenarioPortal2p extends ScenarioPortal {
    boolean secondPlayer() {
        return true;
    }
}
