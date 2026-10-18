package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "nonpc" (S4, suites worldnonpc with {@code spawn-npcs=false} and worldnonpc1 with the default): {@code ServerWorld.tickEntity}
 * removes a villager ({@code Npc}) the first time it ticks when the server does not spawn NPCs (it still ticks that once), as it removes
 * animals and water mobs without {@code spawn-animals}. The player uses villager spawn eggs on the floor at 5, 8 and 11 (the third on
 * the first villager's own cell edge), and a pig egg at 14; the villagers appear (spawn packets) and, with the setting off, go at the
 * next removal pass; the pig stays. A second player watches from 40.
 */
final class ScenarioNonpc extends StageMode {
    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) PotionUtil.pinItemRandom(c, 302);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 4, py, pz - 4, px + 4, py + 4, pz + 4, 0);
            fill(c, px - 4, py - 1, pz - 4, px + 4, py - 1, pz + 4, 1);
            give(c, 0, 383, 3, 120);
            give(c, 1, 383, 1, 90);
            click(5, px + 2, py - 1, pz, 1);
            click(8, px, py - 1, pz + 2, 1);
            click(11, px - 2, py - 1, pz, 1);
            select(13, 1);
            click(14, px, py - 1, pz - 2, 1);
        }
        runPlan(c);
    }
}
