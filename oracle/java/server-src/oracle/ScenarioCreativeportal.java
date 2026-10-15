package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "creativeportal" (D230, play-test 2 item 7): mining portal blocks. Two lit nether portals (2 x 3 interiors, obsidian
 * frames along x at rows pz+1 and pz+3), an end portal block and an end portal frame with an eye on the stage. At 3 the
 * player becomes creative and mines one block of the first portal (the others collapse), the end portal block and the frame;
 * at 24 the player is a survivor again and tries the second portal (a hardness of -1: it stays). The static
 * {@code Item.random} is pinned at tick 1. A second player watches from 40.
 */
final class ScenarioCreativeportal extends StageMode {
    void frame(Ctx c, int z) {
        fill(c, px - 1, py - 1, z, px + 2, py - 1, z, 49);
        fill(c, px - 1, py + 3, z, px + 2, py + 3, z, 49);
        fill(c, px - 1, py, z, px - 1, py + 2, z, 49);
        fill(c, px + 2, py, z, px + 2, py + 2, z, 49);
        fill(c, px, py, z, px + 1, py + 2, z, 0);
        for (int x = px; x <= px + 1; x++) for (int y = py; y <= py + 2; y++) put(c, x, y, z, 90, 0);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) PotionUtil.pinItemRandom(c, 230);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            frame(c, pz + 1);
            frame(c, pz + 3);
            put(c, px - 3, py, pz + 2, 119, 0);
            put(c, px + 3, py, pz + 2, 120, 4);
            // creative: one portal block (the rest collapse), the end portal block, the frame
            mine(6, 0, px, py, pz + 1);
            mine(12, 0, px - 3, py, pz + 2);
            mine(16, 0, px + 3, py, pz + 2);
            // survival: the second portal block of the middle row
            mine(28, 40, px + 1, py + 1, pz + 3);
            mine(44, 56, px + 1, py + 1, pz + 3);
        }
        if (c.i == 3) gameMode(c, 1);
        if (c.i == 24) gameMode(c, 0);
        runGives(c);
        if (c.i < 4) return;
        runPlan(c);
    }
}
