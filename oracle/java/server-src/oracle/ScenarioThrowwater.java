package oracle;

import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "throwwater": throwables entering water. A player looking east (yaw 270) throws over a corridor whose floor is a
 * pond (still water four deep, from px + 2 to px + 70, between stone walls): snowballs (pitch -20: a long arc, 60: steeply
 * down, fast, -5), an egg (-40), an experience bottle (-30), a splash potion (-30) and an ender pearl (-15). Each entering
 * the water is {@code Entity.checkWaterCollisions}: the "liquid.splash" sound (volume from the velocity at the moment, pitch
 * from the entity's Random), the bubbles and the splash (draws only; a server shows no particles); the thrown entity's drag in
 * water (0.8) and its "bubble" trail are the client's. The static {@code Item.random} (the throw sound's pitch) is pinned at
 * tick 1. No second player, no animals. 360 ticks.
 */
final class ScenarioThrowwater extends StageBase {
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
        if (c.i == 1) PotionUtil.pinItemRandom(c, 211);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            // clear air above, a stone floor under the player, the pond (floor py - 5, water py - 4 .. py - 1) with walls
            fill(c, px - 1, py - 5, pz - 3, px + 70, py + 10, pz + 3, 0);
            fill(c, px - 1, py - 5, pz - 3, px + 71, py - 5, pz + 3, 1);
            fill(c, px - 1, py - 4, pz - 3, px + 71, py - 1, pz - 2, 1);
            fill(c, px - 1, py - 4, pz + 2, px + 71, py - 1, pz + 3, 1);
            fill(c, px + 71, py - 4, pz - 3, px + 71, py + 3, pz + 3, 1);
            fill(c, px - 1, py - 4, pz - 1, px + 1, py - 1, pz + 1, 1);
            fill(c, px + 2, py - 4, pz - 1, px + 70, py - 1, pz + 1, 9);
            give(c, 0, 332, 8, 0);
            give(c, 1, 384, 8, 0);
            give(c, 2, 373, 8, 16421);
            give(c, 3, 368, 4, 0);
            give(c, 4, 344, 8, 0);
            c.lines.add("stagepos d:" + Long.toHexString(Double.doubleToRawLongBits(c.p.x)) + " d:" + Long.toHexString(Double.doubleToRawLongBits(c.p.y))
                    + " d:" + Long.toHexString(Double.doubleToRawLongBits(c.p.z)));
            int t = 10;
            float[][] plan = {
                {0, 332, 0, -20}, {0, 332, 0, 60}, {0, 332, 0, -5},
                {4, 344, 0, -40},
                {1, 384, 0, -30},
                {2, 373, 16421, -30},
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
