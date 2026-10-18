package oracle;

/**
 * Variant "b4qrain" (B4): rain and the dimensions. The overworld rains from tick 3 (the rain strength grows 0.01 a tick); the invulnerable
 * player takes a portal to the Nether at 60 (rain strength 0.57 by then; the Nether's weather is its own and clear:
 * {@code sendWorldInfo} for a world that is not raining sends nothing about rain) and comes back (the rain packets again), then the
 * rain is switched off at 150 (the overworld's own world tick tells the players of the overworld; a player in the Nether is told
 * nothing, and when it is back it is told as {@code sendWorldInfo} does).
 */
final class ScenarioB4qrain extends ScenarioB4q {
    int portalTick() {
        return 60;
    }

    boolean owTick(Ctx c, int i) throws Exception {
        if (i == 3) {
            c.world.getData().setRaining(true);
            c.world.getData().setRainTime(100000);
            c.lines.add("wweather i:3 i:1 i:100000");
        }
        return false;
    }

    boolean otherTick(Ctx c, int dim) throws Exception {
        if (hops == 1 && since == 2) {
            // (set while the player is in the Nether: the overworld's world tick has no player to tell)
            c.world.getData().setRaining(false);
            c.world.getData().setRainTime(100000);
            c.lines.add("wweather i:" + c.i + " i:0 i:100000");
        }
        return false;
    }
}
