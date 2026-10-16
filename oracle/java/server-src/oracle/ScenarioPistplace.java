package oracle;

import java.util.Random;

/**
 * Variant "pistplace" (P15, block placement against fast piston clocks, server side only): the player (creative from tick 3) stands
 * still while eight pistons (both kinds, facing east / west / up / south / north / down) cycle on clocks of 2 to 6 ticks (a
 * redstone block beside or above each, toggled by the probe: pulses of 1 tick up to half the period), and puts blocks against
 * random faces of random cells within reach (stone, rails of every kind, redstone block, sand, pistons, dust, torch, repeater,
 * glass, slab, ladder; right-clicks on the face; the player's yaw turns every 25 ticks, which changes how a piston is placed)
 * and breaks random cells (instant in creative). Clicks, selections and the yaw are recorded as client packets; the blocks of the
 * box are compared every tick ({@link EdgeBase}). 260 ticks.
 */
class ScenarioPistplace extends EdgeBase {
    static final int[] ITEMS = {1, 66, 27, 28, 157, 152, 12, 33, 29, 331, 50, 356, 20, 44, 65, 76, 5, 321, 389, 321, 389};
    static final int[] FACES = {5, 4, 1, 3, 2, 0, 5, 1};
    static final int[] PERIOD = {2, 3, 4, 5, 6, 3, 4, 2};
    Random rnd;
    int slot = 0;

    long seed() {
        return 7L;
    }

    int ticks() {
        return 260;
    }

    void before(Ctx c) throws Exception {
        begin(c);
        int i = c.i;
        if (i == 1) rnd = new Random(seed());
        if (i == 2) {
            stage(c);
            int k = 0;
            for (int gz = 0; gz < 2; gz++) {
                for (int gx = 0; gx < 4; gx++, k++) {
                    int x = px - 3 + 2 * gx, z = pz + 2 + 2 * gz;
                    int f = FACES[k];
                    put(c, x, py, z, k % 2 == 0 ? 33 : 29, f);
                    int sx = x, sy = py + 1, sz = z;
                    if (f == 1) {
                        sy = py;
                        sz = z - 1;
                    }
                    for (int t = 6 + k; t < ticks() - 10; t += PERIOD[k]) {
                        later(t, sx, sy, sz, 152, 0);
                        later(t + 1 + (PERIOD[k] > 3 && k % 3 == 0 ? PERIOD[k] / 2 : 0), sx, sy, sz, 0, 0);
                    }
                }
            }
            // some floor to place things on beside the pistons
            put(c, px - 4, py, pz + 3, 1, 0);
            put(c, px + 4, py, pz + 3, 1, 0);
            for (int s = 0; s < ITEMS.length && s < 9; s++) give(c, s, ITEMS[s], 64, 0);
        }
        if (i == 3) gameMode(c, 1);
        // the hotbar is refilled with other things now and then
        if (i % 40 == 20) {
            for (int s = 0; s < 9; s++) give(c, s, ITEMS[rnd.nextInt(ITEMS.length)], 64, 0);
        }
        if (i >= 8 && i < ticks() - 10) {
            if (i % 25 == 0) yaw(i, 90.0F * rnd.nextInt(4));
            if (rnd.nextInt(10) < 6) {
                int s = rnd.nextInt(9);
                if (s != slot) {
                    select(i, s);
                    slot = s;
                }
                int x = px - 4 + rnd.nextInt(9), y = py - 1 + rnd.nextInt(4), z = pz + 1 + rnd.nextInt(5);
                if (rnd.nextInt(10) == 0) {
                    at(i, 0, x, y, z);
                } else {
                    click(i, x, y, z, rnd.nextInt(6));
                }
            }
        }
        runPlan(c);
        runSched(c);
    }
}

/** Variant "pistplace2": another seed. */
final class ScenarioPistplace2 extends ScenarioPistplace {
    long seed() {
        return 77L;
    }
}

/** Variant "pistplace3": another seed, long (700 ticks). */
final class ScenarioPistplace3 extends ScenarioPistplace {
    long seed() {
        return 777L;
    }

    int ticks() {
        return 700;
    }
}
