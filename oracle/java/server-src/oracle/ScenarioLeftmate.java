package oracle;

import net.minecraft.item.ItemStack;

/**
 * Variant "leftmate" (D22x): a mate that leaves the world. The first player holds wheat (given at 3) and feeds two pairs of
 * cows (92) standing 6 blocks apart 4 blocks east and west of it (placed at 4; fed at 10..13): each cow of a pair finds
 * the other and walks to it. The second cow of the east pair is removed ({@code remove()}) at 20, the second cow of the
 * west pair at 31 (when they are about to meet); the survivors then wander on until 140. 140 ticks.
 */
final class ScenarioLeftmate extends ScenarioLeft {
    int[] cows = new int[4];

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) level(c, 24);
        if (c.i == 3) {
            c.p.inventory.items[0] = new ItemStack(296, 16, 0);
            c.lines.add("give i:" + c.i + " i:0 i:296 i:16 i:0");
        }
        if (c.i == 4) {
            cows[0] = mob(c, 92, px + 4.5, py, pz - 3.5);
            cows[1] = mob(c, 92, px + 4.5, py, pz + 2.5);
            cows[2] = mob(c, 92, px - 3.5, py, pz - 3.5);
            cows[3] = mob(c, 92, px - 3.5, py, pz + 2.5);
        }
        if (c.i >= 10 && c.i <= 13) interact(c, cows[c.i - 10], 0);
        if (c.i == 20) kill(c, cows[1]);
        if (c.i == 31) kill(c, cows[3]);
    }
}
