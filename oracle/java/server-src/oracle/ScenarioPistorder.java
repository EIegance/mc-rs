package oracle;

import net.minecraft.entity.Entity;

/**
 * Variant "pistorder" (parity-read-tick-order row 3): the order the block entities tick in. {@code World.tickEntities} has one list
 * ({@code blockEntities}, in insertion order): a moving piston block ticks (pushes the entities in its way) where it stands in it, and a
 * hopper listed after it ticks after it. As {@link ScenarioPistportal} the player stands in the Nether away from the portal; the
 * overworld has nobody in it (and still ticks). In the overworld, 40 ticks after the arrival, two lanes (x = cx + 2 and cx + 5): a piston
 * at z = cz - 3 facing +z, and an item at rest in the cell in front of it (z = cz - 2, a tenth of the way in). A hopper in the floor cell
 * two cells ahead (z = cz - 1) takes what lies in the cell above it. Lane A gets its hopper one tick after the redstone block that
 * starts the piston (so the hopper is listed after the moving block, which the piston's event made in the tick before: at 61); lane B had
 * its hopper before the piston (at 50: the control, listed before). The head extends in two ticks and pushes the item half a cell, then
 * the rest: the hopper that ticks after the moving block sees the item in its cell in the tick the head arrives.
 * (As captured the items slide sideways, out of their lanes, before the heads arrive - the probe's items start with a velocity of their own -
 * so this golden does not tell the orders apart: it is a regression oracle of the pistons' timeline; the order is pinned by a unit test.)
 * Recorded as {@code pse i:tick i:kind d:x d:y d:z i:extra i:fire i:rest i:fallingTicks}, {@code setb}.
 */
final class ScenarioPistorder extends ScenarioNether {
    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    void ent(Ctx c, int kind, double x, double y, double z, int extra, int fire, boolean rest, int fallingTicks) {
        Entity e = Dimmake.make(c.world, kind, x, y, z, 0.0, 0.0, 0.0, extra);
        if (rest) {
            e.velocityX = 0.0;
            e.velocityY = 0.0;
            e.velocityZ = 0.0;
        }
        c.world.addEntity(e);
        c.lines.add("pse i:" + c.i + " i:" + kind + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " i:" + extra + " i:" + fire + " i:" + (rest ? 1 : 0) + " i:" + fallingTicks);
    }

    void netherTick(Ctx c, int since) throws Exception {
        if (since == 30) {
            // a floor under the player (else he is kicked for floating after 80 ticks)
            int bx = net.minecraft.util.math.MathHelper.floor(c.p.x), by = net.minecraft.util.math.MathHelper.floor(c.p.y), bz = net.minecraft.util.math.MathHelper.floor(c.p.z);
            nfill(c, bx - 2, by - 1, bz - 2, bx + 2, by - 1, bz + 2, 87);
        }
        int[] lanes = {cx + 2, cx + 5};
        if (since == 40) {
            for (int x : lanes) {
                setb(c, x, py, cz - 3, 33, 3, 3);
                ent(c, 1, x + 0.5, py + 0.13, cz - 2 + 0.1, 0, 0, true, 0);
            }
        }
        // lane B's hopper, before the piston's moving block
        if (since == 50) setb(c, lanes[1], py - 1, cz - 1, 154, 0, 3);
        // the redstone blocks start both pistons in the same tick
        if (since == 60) {
            for (int x : lanes) setb(c, x - 1, py, cz - 3, 152, 0, 3);
        }
        // lane A's hopper, after the moving block it listed in the tick before
        if (since == 61) setb(c, lanes[0], py - 1, cz - 1, 154, 0, 3);
    }
}
