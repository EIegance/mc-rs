package oracle;

/**
 * Variant "leftender" (D225): an enderman whose walk target left the world. At night (15000 at 1) an enderman (58) stands
 * 4 blocks east and 3 south of the first player (at 4); a creeper placed 9 blocks east of the player at 5 walks up to it and explodes
 * beside the enderman: the blast hurts it with the creeper as the attacker (the walk target), the creeper is gone, and the
 * enderman's AI goes on with that stale target. 120 ticks.
 */
final class ScenarioLeftender extends ScenarioLeft {
    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) c.world.getData().setTimeOfDay(15000L);
        if (c.i == 2) level(c, 24);
        if (c.i == 4) mob(c, 58, px + 4.5, py, pz + 3.5);
        if (c.i == 5) mob(c, 50, px + 9.5, py, pz + 0.5);
    }
}
