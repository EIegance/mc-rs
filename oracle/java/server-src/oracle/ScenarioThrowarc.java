package oracle;

import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "throwarc" (D210): the flight of every kind of throwable, from a player looking east (yaw 270) at different pitches
 * over a flat corridor (stone floor px - 1..px + 70 by pz - 2..pz + 2, clear air ten high). Snowballs (pitch -20, 0, 25),
 * experience bottles (-30, 0: the 20 degrees higher aim, speed 0.7, gravity 0.07), splash potions (-30, 10: speed 0.5, gravity
 * 0.05) and at the end an ender pearl (-15: the teleport). Every tick's entity states ({@code estate}: position, velocity, angles)
 * are in the golden, which is what the sandbox's throws (a body whose {@code y} is at the eyes) are compared with. The static
 * {@code Item.random} (the throw sound's pitch) is pinned at tick 1. No second player. 360 ticks.
 */
final class ScenarioThrowarc extends StageBase {
    /** {tick, slot, id, damage, pitch}. */
    final java.util.List<float[]> throwsAt = new java.util.ArrayList<float[]>();

    /** No second player: a snowball thrown level would hit it where it stands (the spawn area). */
    boolean secondPlayer() {
        return false;
    }

    void look(Ctx c, float yaw, float pitch) throws Exception {
        PlayerMovePacket.Angles pk = new PlayerMovePacket.Angles();
        pk.yaw = yaw;
        pk.pitch = pitch;
        pk.onGround = true;
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) PotionUtil.pinItemRandom(c, 210);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 1, py, pz - 2, px + 70, py + 10, pz + 2, 0);
            fill(c, px - 1, py - 1, pz - 2, px + 70, py - 1, pz + 2, 1);
            give(c, 0, 332, 8, 0);
            give(c, 1, 384, 8, 0);
            give(c, 2, 373, 8, 16421);
            give(c, 3, 368, 4, 0);
            c.lines.add("stagepos d:" + Long.toHexString(Double.doubleToRawLongBits(c.p.x)) + " d:" + Long.toHexString(Double.doubleToRawLongBits(c.p.y))
                    + " d:" + Long.toHexString(Double.doubleToRawLongBits(c.p.z)));
            int t = 10;
            float[][] plan = {
                {0, 332, 0, -20}, {0, 332, 0, 0}, {0, 332, 0, 25},
                {1, 384, 0, -30}, {1, 384, 0, 0},
                {2, 373, 16421, -30}, {2, 373, 16421, 10},
                {3, 368, 0, -15},
            };
            for (float[] p : plan) {
                throwsAt.add(new float[]{t, p[0], p[1], p[2], p[3]});
                t += 45;
            }
        }
        for (float[] th : throwsAt) {
            int t = (int) th[0];
            if (c.i == t - 2) selectSlot(c, (int) th[1]);
            if (c.i == t - 1) look(c, 270.0F, th[4]);
            if (c.i == t) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, (int) th[2], 1, (int) th[3], 0.0F, 0.0F, 0.0F));
        }
    }
}
