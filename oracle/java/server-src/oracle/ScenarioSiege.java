package oracle;

/**
 * Variant "siege" (D157): the village siege. The two rows of seven huts of "villagemate" (28 doors) with twenty villagers
 * (the siege wants ten doors and twenty villagers in a village near a player). The scenario starts by day (the siege's
 * state 0), at tick 220 the time of day is set to 17900 ({@code wtime i:tick i:timeOfDay}), so midnight (time of day
 * 18000, the celestial angle in [0.5, 0.501]) comes at about 320: the roll {@code World.random.nextInt(10) == 0} is
 * pinned to 0 from 300 to 345 ({@code wpin}) and the siege starts ({@code initSiege}: a place on the circle round
 * the village, {@code findSpawnPos}, which in vanilla can never return a position: every tick of the rest of the night
 * the siege draws again and spawns nothing). 880 ticks.
 */
class ScenarioSiege extends ScenarioVillage {
    {
        profs = new int[20];
        for (int k = 0; k < 20; k++) profs[k] = k % 5;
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
        double[][] s = new double[20][];
        for (int k = 0; k < 20; k++) s[k] = new double[]{px + 14.5 + (k % 10) * 2.5, pz + 4.5 + (k / 10) * 2.5};
        return s;
    }

    long startTime() {
        return 17900L;
    }

    /** {@code siege i:tick i:state i:ready i:zombieCount i:cooldown}: the siege's fields before the tick. */
    void siegeLine(Ctx c) throws Exception {
        java.lang.reflect.Field vf = Names.field(net.minecraft.world.World.class, "villageSiege");
        vf.setAccessible(true);
        Object vs = vf.get(c.world);
        String[] names = {"state", "ready", "zombieCount", "cooldown"};
        StringBuilder sb = new StringBuilder("siege i:" + c.i);
        for (String n : names) {
            java.lang.reflect.Field f = Names.field(net.minecraft.world.village.VillageSiege.class, n);
            f.setAccessible(true);
            Object v = f.get(vs);
            sb.append(" i:").append(v instanceof Boolean ? ((Boolean) v ? 1 : 0) : (Integer) v);
        }
        c.lines.add(sb.toString());
    }

    void extra(Ctx c) throws Exception {
        siegeLine(c);
        if (c.i == 220) {
            c.world.getData().setTimeOfDay(startTime());
            c.lines.add("wtime i:220 l:" + startTime());
        }
        if (c.i == 300) PinRandom.world(c, 10, 0);
        if (c.i == 345) PinRandom.world(c, 0, 0);
    }
}
