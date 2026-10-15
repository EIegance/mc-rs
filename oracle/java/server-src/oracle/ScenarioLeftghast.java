package oracle;

/**
 * Variant "leftghast" (D225): a ghast fireball whose shooter has left the world. Four ghasts (56) hover over the floor around
 * the first player (12 blocks east / west, 3 up, 12 north / south) from 3; each aims at the players and, 20 ticks after
 * it sees one, launches a fireball; the ghasts are removed ({@code remove()}) at 30, 34, 38, 42 while their fireballs fly (the
 * fireball's shooter is then an object that left the world: its blast and the damage it does, a hit ghast aside). 80 ticks.
 */
final class ScenarioLeftghast extends ScenarioLeft {
    static final int[] KILLS = {30, 34, 38, 42};
    int[] ghasts = new int[4];

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) level(c, 30);
        if (c.i == 3) {
            ghasts[0] = mob(c, 56, px + 12.5, py + 3, pz + 0.5);
            ghasts[1] = mob(c, 56, px - 11.5, py + 3, pz + 0.5);
            ghasts[2] = mob(c, 56, px + 0.5, py + 3, pz + 12.5);
            ghasts[3] = mob(c, 56, px + 0.5, py + 3, pz - 11.5);
        }
        for (int k = 0; k < 4; k++) if (c.i == KILLS[k]) kill(c, ghasts[k]);
    }
}
