package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "np7endsleep" (NP7): a sleeping player on an end portal. At 5 a stage (stone floor, air) and a bed beside the standing
 * player are set, the time of day is 15000 (recorded as {@code settime}); at 8 the client right-clicks the bed and lies down; at
 * 12 an end portal block is set over the bed's head, where the sleeping player's box (0.2 wide) reaches into: his next move
 * touches it and {@code changeDimension(1)} takes him to the End asleep.
 */
final class ScenarioNp7endsleep extends ScenarioEndenter {
    int hx, hy, hz;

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
            // a bed facing south: the foot at (px + 2, py, pz), the head at (px + 2, py, pz + 1)
            setb(c, px + 2, py, pz, 26, 0, 2);
            setb(c, px + 2, py, pz + 1, 26, 8, 2);
            hx = px + 2;
            hy = py;
            hz = pz + 1;
            c.world.getData().setTimeOfDay(15000L);
            c.lines.add("settime i:" + c.i + " l:15000");
        }
        if (i == 8) PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(px + 2, py, pz, 1, -1, 0, 0, 0.5F, 0.5F, 0.5F));
        if (i == 12) setb(c, hx, hy + 1, hz, 119, 0, 2);
        int dim = c.p.dimension;
        if (dim != lastDim) {
            lastDim = dim;
            arrival = i;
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
