package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "b4end90" (B4): a nether portal block (90) IN THE END. The {@link ScenarioEndenter} journey into the End (an end portal
 * around the standing player at tick 5, the player invulnerable on arrival: a portal takes no time), then a single portal block,
 * no frame, set in the player's own cell: {@code PortalBlock.onEntityCollision} -> {@code setInPortal} -> the base tick's
 * {@code changeDimension(dimension == -1 ? 0 : -1)}, from the End to the NETHER (the Nether's {@code PortalForcer} with the End's
 * coordinates divided by 8). In the Nether the client walks into the portal the forcer built, to the overworld (coordinates times
 * eight), and on: it keeps hopping in and out of the portal it arrives at, so the finders ("found" / "cached" / "built") of both
 * worlds run for the End's coordinates too.
 */
class ScenarioB4end90 extends ScenarioDims {
    int px, py, pz;
    int hops = 0;
    int[] target;

    void arrived(Ctx c, int dim) {
        hops++;
        target = null;
    }

    /** Subclass hook: the client of the player in limbo in the Nether (default: it stands). */
    void limboTick(Ctx c) throws Exception {
        step(c, 0, 0, true);
    }

    void script(Ctx c, int dim) throws Exception {
        int i = c.i;
        if (dim == 0 && hops == 0) {
            if (i == 2) {
                px = MathHelper.floor(c.p.x);
                py = MathHelper.floor(c.p.y);
                pz = MathHelper.floor(c.p.z);
            }
            if (i == 5) {
                fillIn(c, 0, px - 5, py - 3, pz - 5, px + 5, py - 1, pz + 5, 1);
                fillIn(c, 0, px - 5, py, pz - 5, px + 5, py + 4, pz + 5, 0);
                for (int k = -1; k <= 1; k++) {
                    put(c, 0, px + k, py, pz - 2, 120, 4, 2);
                    put(c, 0, px + k, py, pz + 2, 120, 6, 2);
                    put(c, 0, px - 2, py, pz + k, 120, 7, 2);
                    put(c, 0, px + 2, py, pz + k, 120, 5, 2);
                }
                for (int x = -1; x <= 1; x++) for (int z = -1; z <= 1; z++) put(c, 0, px + x, py, pz + z, 119, 0, 2);
            }
            step(c, 0, 0, true);
            return;
        }
        if (dim == 1) {
            if (since == 1) invulnerable(c);
            if (since == 3 && hops == 1) {
                // a lone portal block in the player's cell
                put(c, 1, MathHelper.floor(c.p.x), MathHelper.floor(c.p.y), MathHelper.floor(c.p.z), 90, 0, 2);
            }
            step(c, 0, 0, true);
            return;
        }
        if (dim == -1 && hops == 2) {
            // the player that left the End by a nether portal block: it is in the Nether's chunk map but in none of its entity lists
            limboTick(c);
            return;
        }
        // in the Nether or back in the overworld: walk into the portal the forcer made, after the cooldown has run out
        if (hops >= 7 || since < 14) {
            step(c, 0, 0, true);
            return;
        }
        if (target == null) {
            target = findBlock(c, dim, 90, MathHelper.floor(c.p.x), MathHelper.floor(c.p.y), MathHelper.floor(c.p.z), 4, 3, 4);
            c.lines.add("target i:" + c.i + " i:" + (target == null ? 0 : 1));
        }
        if (target == null) {
            step(c, 0, 0, true);
            return;
        }
        walkTo(c, target[0] + 0.5, target[2] + 0.5);
    }
}
