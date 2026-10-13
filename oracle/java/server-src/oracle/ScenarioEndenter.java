package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "endenter" (D163): the third dimension. A completed end portal (twelve frames with eyes, nine portal blocks, made
 * with {@code setb}) is built around the standing player at tick 5: the portal block in the player's own cell makes its move
 * of that tick call {@code changeDimension(1)} in the middle of {@code Entity.move} (the teleport to the End's forced spawn
 * point, the respawn packet, the 5 x 5 obsidian platform at (100, 49, 0), the chunk map of the End: its main island is
 * populated, which makes the ender dragon at (0, 128, 0) and a crystal on each obsidian pillar). The client answers the
 * teleport and stands on the platform; the End is recorded as for ScenarioEnd.
 */
class ScenarioEndenter extends ScenarioEnd {
    int px, py, pz;
    int lastDim = 0;
    int arrival = -1;

    /** Subclass hook: called every tick from the arrival on (not the arrival tick itself), before the client's packet. */
    void endTick(Ctx c, int since) throws Exception {
    }

    /** Subclass hook: what the client sends after the answer to the arrival's teleport (default: it stands). */
    void endStep(Ctx c, int since) throws Exception {
        step(c, 0, 0, true);
    }

    void script(Ctx c) throws Exception {
        int i = c.i;
        if (i == 1) {
            standStill(c);
            return;
        }
        if (i == 5) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 5, py - 3, pz - 5, px + 5, py - 1, pz + 5, 1);
            fill(c, px - 5, py, pz - 5, px + 5, py + 4, pz + 5, 0);
            for (int k = -1; k <= 1; k++) {
                setb(c, px + k, py, pz - 2, 120, 4, 2);
                setb(c, px + k, py, pz + 2, 120, 6, 2);
                setb(c, px - 2, py, pz + k, 120, 7, 2);
                setb(c, px + 2, py, pz + k, 120, 5, 2);
            }
            for (int x = -1; x <= 1; x++) for (int z = -1; z <= 1; z++) setb(c, px + x, py, pz + z, 119, 0, 2);
        }
        int dim = c.p.dimension;
        if (dim != lastDim) {
            lastDim = dim;
            arrival = i;
            // the teleport of the arrival, answered where the server put the player
            step(c, 0, 0, false);
            return;
        }
        if (arrival >= 0 && dim == 1) {
            endTick(c, i - arrival);
            endStep(c, i - arrival);
            return;
        }
        step(c, 0, 0, true);
    }
}
