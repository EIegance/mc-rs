package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "endeye" (D163): eyes of ender. The player stands on a stone floor with sixteen eyes; three blocks ahead a ring of
 * twelve end portal frames (a 3 x 3 hole between them, each frame facing it) stands at the floor's level. The client:
 * throws an eye into the air (tick 3: {@code EnderEyeItem.startUsing} finds the nearest stronghold, the eye flies towards it and,
 * after 80 ticks, drops as an item or breaks), inserts an eye into each frame in turn (ticks 10 to 21: the last one completes
 * the ring and makes the nine portal blocks; the earlier ones run the completeness check to different depths), uses an eye on a
 * frame that has one, on stone and on a portal block (nothing happens), tries to throw looking at a frame (tick 50: nothing)
 * and throws two more (ticks 70, 100).
 */
final class ScenarioEndeye extends ScenarioEnd {
    int px, py, pz, cx, cz;
    int left = 16;

    void script(Ctx c) throws Exception {
        int i = c.i;
        if (i == 1) {
            standStill(c);
            return;
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            cx = px;
            cz = pz + 5;
            fill(c, px - 5, py - 4, pz - 2, px + 5, py - 1, pz + 9, 1);
            fill(c, px - 5, py, pz - 2, px + 5, py + 6, pz + 9, 0);
            // the ring: frames at the floor's level, facing the hole (metadata 0 south, 1 west, 2 north, 3 east)
            for (int k = -1; k <= 1; k++) {
                setb(c, cx + k, py - 1, cz - 2, 120, 0, 2);
                setb(c, cx + k, py - 1, cz + 2, 120, 2, 2);
                setb(c, cx - 2, py - 1, cz + k, 120, 3, 2);
                setb(c, cx + 2, py - 1, cz + k, 120, 1, 2);
            }
            // the hole is air
            fill(c, cx - 1, py - 1, cz - 1, cx + 1, py - 1, cz + 1, 0);
            held(c, 0, 381, left, 0);
        }
        // the frames in the order they get their eyes
        int[][] order = {{-1, -2}, {0, -2}, {1, -2}, {-1, 2}, {0, 2}, {1, 2}, {-2, -1}, {-2, 0}, {-2, 1}, {2, -1}, {2, 0}, {2, 1}};
        if (i >= 10 && i <= 21) {
            int[] f = order[i - 10];
            click(c, cx + f[0], py - 1, cz + f[1], 1, new ItemStack(381, left, 0));
            left--;
        } else if (i == 22) {
            // a frame that has an eye
            click(c, cx - 1, py - 1, cz - 2, 1, new ItemStack(381, left, 0));
        } else if (i == 23) {
            // stone, and the portal
            click(c, px + 2, py - 1, pz, 1, new ItemStack(381, left, 0));
        } else if (i == 24) {
            click(c, cx, py - 1, cz, 1, new ItemStack(381, left, 0));
        } else if (i == 3 || i == 70 || i == 100) {
            click(c, -1, 255, -1, 255, new ItemStack(381, left, 0));
            left--;
        } else if (i == 49) {
            lookPitch = 31.0F;
            lookYaw = 0.0F;
        } else if (i == 50) {
            click(c, -1, 255, -1, 255, new ItemStack(381, left, 0));
        } else if (i == 60) {
            lookPitch = 0.0F;
        }
        step(c, 0, 0, true);
    }
}
