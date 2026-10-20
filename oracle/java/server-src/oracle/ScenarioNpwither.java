package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "npwither" (NP3b): an idle wither alone in a 5 x 5 x 8 chamber (stone all round, a stone roof) for 400 ticks, at
 * difficulty normal, mobGriefing off, in the night. NP3 found that the port's wither wanders to another side than the original's at
 * tick 162; this probe leaves it alone from tick 12 to the end (no target, no damage): every tick of its idle movement is compared.
 * Records: the stage's, {@code wsummon} (the wither, not summoned whole: no invulnerable phase).
 */
final class ScenarioNpwither extends WitherBase {
    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            difficulty(c, 2);
            c.world.getGameRules().set("mobGriefing", "false");
            c.lines.add("rule i:1 i:0");
            c.world.getData().setTimeOfDay(15000L);
            c.lines.add("wtime i:1 l:15000");
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 10, py, pz - 14, px + 32, py + 14, pz + 14, 0);
            fill(c, px - 10, py - 1, pz - 14, px + 32, py - 1, pz + 14, 1);
            put(c, px, py - 1, pz, 7, 0);
            fill(c, px + 13, py, pz + 5, px + 19, py + 8, pz + 11, 1);
            fill(c, px + 14, py, pz + 6, px + 18, py + 7, pz + 10, 0);
        }
        if (i == 12) summon(c, px + 16.5, py, pz + 8.5, 0.0F, false);
    }
}
