package oracle;

/**
 * Variant "leftgolem" (D225): a snow golem whose target leaves the world. At night (15000 at 1) a snow golem (97) stands
 * 14 blocks east of the first player in each of four lanes (z -21, -7, +7, +21) and a zombie (54) 15 blocks east of it, both
 * placed at 5; the golem targets a monster in range, walks toward it and throws snowballs; the zombie of each lane is
 * removed ({@code remove()}) at 14, 17, 21, 26 (lanes in that order), the golem's ranged-attack goal still holding it. 70 ticks.
 */
final class ScenarioLeftgolem extends ScenarioLeft {
    static final int[] LANES = {-21, -7, 7, 21};
    static final int[] KILLS = {14, 17, 21, 26};
    int[] zombies = new int[4];

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) c.world.getData().setTimeOfDay(15000L);
        if (c.i == 2) level(c, 40);
        if (c.i == 5) {
            for (int k = 0; k < 4; k++) {
                mob(c, 97, px + 14.5, py, pz + LANES[k] + 0.5);
                zombies[k] = mob(c, 54, px + 29.5, py, pz + LANES[k] + 0.5);
            }
        }
        for (int k = 0; k < 4; k++) if (c.i == KILLS[k]) kill(c, zombies[k]);
    }
}
