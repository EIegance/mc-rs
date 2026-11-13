package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "lockedchest" (parity audit parity-read-blocks, suspect 2): the locked chest (block 95, {@code AprilFoolsChestBlock}) ticks
 * randomly and its tick is {@code world.removeBlock}. At 2 a stage of two layers of locked chests (y + 8 and y + 9, 33 x 33
 * around the player) in the ticking chunks; flags 2 (no neighbour updates). Each removal is a block change packet. 300 ticks.
 */
final class ScenarioLockedchest extends Scenario {
    int px, py, pz;

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 16, py + 8, pz - 16, px + 16, py + 9, pz + 16, 95, 0);
        }
    }
}
