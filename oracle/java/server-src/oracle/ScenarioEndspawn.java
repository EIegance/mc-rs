package oracle;

/**
 * Variant "endspawn" (D163): natural spawning in the End. The {@link ScenarioEndenter} journey to the End with
 * {@code spawn-monsters} on; the client is made invulnerable ({@code invul i:tick}) and stands on the obsidian platform while
 * the natural spawner (TheEndBiome: endermen only, weight 10, groups of 4; the ender dragon counts towards the monster
 * limit) fills the island with endermen.
 */
final class ScenarioEndspawn extends ScenarioEndenter {
    ScenarioEndspawn() {
        recordSpawnOrder = true;
    }

    void endTick(Ctx c, int since) throws Exception {
        if (since == 1) {
            c.p.abilities.invulnerable = true;
            c.lines.add("invul i:" + c.i);
            mobSpawning(c, true);
        }
    }
}
