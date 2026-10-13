package oracle;

/**
 * Variant "golemspawn" (D157): an iron golem spawns in a village. The two rows of seven huts of "villagemate" (28 doors,
 * more than the 20 a golem needs) with twelve villagers (a population of twelve allows one golem). {@code Village.tick}
 * rolls {@code World.random.nextInt(7000) == 0} once per tick, so the roll is pinned to 0 from tick 300 to 340 ({@code
 * wpin}, see {@link PinRandom}): the first tick of the window spawns a golem at a free spot of the village (10 tries), and
 * the village counts it, so it spawns no second one. The golem walks (it wanders through the village, home restricted to
 * 0.6 of the radius), villagers walk past it. 880 ticks.
 */
final class ScenarioGolemspawn extends ScenarioVillage {
    {
        profs = new int[]{0, 1, 2, 3, 4, 0, 1, 2, 3, 4, 0, 1};
    }

    int huts() {
        return 7;
    }

    int spacing() {
        return 6;
    }

    int rows() {
        return 2;
    }

    int zmin() {
        return -18;
    }

    double[][] spots() {
        return new double[][]{{px + 24.5, pz + 5.5}, {px + 26.5, pz + 7.5}, {px + 22.5, pz + 6.5}, {px + 24.5, pz + 3.5}, {px + 27.5, pz + 4.5}, {px + 21.5, pz + 4.5},
                {px + 28.5, pz + 6.5}, {px + 25.5, pz + 7.5}, {px + 23.5, pz + 5.5}, {px + 26.5, pz + 4.5}, {px + 20.5, pz + 6.5}, {px + 29.5, pz + 5.5}};
    }

    void extra(Ctx c) throws Exception {
        if (c.i == 879) D157.dumpAll(c);
        if (c.i == 300) PinRandom.world(c, 7000, 0);
        if (c.i == 340) PinRandom.world(c, 0, 0);
    }
}
