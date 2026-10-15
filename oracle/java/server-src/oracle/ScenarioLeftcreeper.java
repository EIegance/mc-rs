package oracle;

/**
 * Variant "leftcreeper" (D22x): a creeper whose target logs off. At night (15000 at 1) the second player stands 5 blocks
 * west of the first (42); creeper A is placed 6 blocks west of it at 44, targets it (the nearer player), walks up and swells
 * within 3 blocks; the second player's connection is lost at 66 while the fuse burns (the ignite goal goes on with the target
 * it holds: the object of the player that left), and creeper A explodes. Creeper B is placed 8 blocks west of the
 * first player at 100 and targets it (the second player is gone). 150 ticks.
 */
final class ScenarioLeftcreeper extends ScenarioLeft {
    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) c.world.getData().setTimeOfDay(15000L);
        if (c.i == 2) level(c, 24);
        second(c, 42, -5.0, 0.0, 66);
        if (c.i == 44) mob(c, 50, c.p.x - 11.5, py, c.p.z);
        if (c.i == 100) mob(c, 50, c.p.x - 8.5, py, c.p.z + 0.5);
    }
}
