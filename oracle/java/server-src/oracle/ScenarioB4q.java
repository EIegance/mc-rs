package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Base of the player-quirk portal soaks of B4 (variants {@code b4q*}): the standing player gets a lone nether portal block in its own
 * cell in the overworld ({@link #portalTick}), so it changes dimension with whatever state the subclass gave it (a chest window open,
 * a golden apple being eaten, water over its head, health 0, a saddled pig under it, a lead in its hand, ...). In the Nether it stands
 * for 14 ticks, then walks into the portal the {@code PortalForcer} built (the way back, with whatever state the arrival left). The
 * survival player takes the 80 ticks of a portal, the invulnerable one none ({@link #invul}).
 */
class ScenarioB4q extends ScenarioDims {
    int hops = 0;
    int bx, by, bz;
    int[] target;
    double awayX, awayZ;

    /** Whether the player is made invulnerable at tick 2 (no portal time). */
    boolean invul() {
        return true;
    }

    int portalTick() {
        return 12;
    }

    /** Hook, every overworld tick from 2 on before the first portal trip, after the cell is known; true: the hook queued the client's packet. */
    boolean owTick(Ctx c, int i) throws Exception {
        return false;
    }

    /** Hook, every tick in the Nether (and on the way back); true: the hook queued the client's packet. */
    boolean otherTick(Ctx c, int dim) throws Exception {
        return false;
    }

    void arrived(Ctx c, int dim) throws Exception {
        hops++;
        target = null;
    }

    void script(Ctx c, int dim) throws Exception {
        int i = c.i;
        if (i == 2) {
            bx = MathHelper.floor(me(c).x);
            by = MathHelper.floor(me(c).y);
            bz = MathHelper.floor(me(c).z);
            if (invul()) invulnerable(c);
        }
        if (dim == 0 && hops == 0) {
            boolean did = owTick(c, i);
            if (i == portalTick()) put(c, 0, bx, by, bz, 90, 0, 2);
            if (!did) step(c, 0, 0, true);
            return;
        }
        if (otherTick(c, dim)) return;
        if (hops == 1 && dim == -1) {
            // the way back: the player arrives touching the portal (its cooldown would be renewed every tick); it walks 3 blocks away from
            // the portal's plane, waits for the cooldown, and walks in
            if (since == 2) {
                target = findBlock(c, dim, 90, MathHelper.floor(me(c).x), MathHelper.floor(me(c).y), MathHelper.floor(me(c).z), 4, 3, 4);
                c.lines.add("target i:" + c.i + " i:" + (target == null ? 0 : 1));
                if (target != null) {
                    net.minecraft.world.World w = worldOf(c, dim);
                    if (w.getBlock(target[0] + 1, target[1], target[2]) == 90 || w.getBlock(target[0] - 1, target[1], target[2]) == 90) {
                        awayX = 0;
                        awayZ = me(c).z - (target[2] + 0.5) >= 0 ? 0.25 : -0.25;
                    } else {
                        awayZ = 0;
                        awayX = me(c).x - (target[0] + 0.5) >= 0 ? 0.25 : -0.25;
                    }
                }
            }
            if (target != null && since >= 3 && since < 15) {
                step(c, awayX, awayZ, true);
                return;
            }
            if (target != null && since >= 30) {
                walkTo(c, target[0] + 0.5, target[2] + 0.5);
                return;
            }
        }
        step(c, 0, 0, true);
    }
}
