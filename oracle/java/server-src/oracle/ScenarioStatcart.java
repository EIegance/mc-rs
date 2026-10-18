package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "statcart" (A1 part 1, the statistics and achievements the server sends): the minecart kilometre ("onARail"). The
 * achievement is sent on every tick the rider moves once the player is 1000 blocks (squared distance 1000000, in float
 * arithmetic, to the block where the ride's first moving tick was) from where the ride began. A real ride of a thousand
 * blocks takes 2500 ticks, so the probe sets the private start position ({@code mcstart}): ride 1 starts 999 blocks behind (the
 * tick the block coordinate changes the distance is exactly 1000: sent from then on); the player gets off, which clears the start
 * position, and ride 2 on another cart sends nothing for a while, then the start is set 599 blocks behind in x, 640 above and 480 ahead in z
 * (squared distance 358801 + 409600 + 230400 = 998801) and the cart moving one block more makes it exactly 1000000. Rails are set without neighbour updates, the
 * minecarts get their speed from the probe ({@code mcvel}).
 */
final class ScenarioStatcart extends Scenario {
    int px, py, pz;
    int cart1 = -1, cart2 = -1;
    /** The ticks at which the client answers the server's teleport (a mount, a dismount) with the position the server has. */
    final java.util.Set<Integer> answers = new java.util.HashSet<Integer>();

    int oent(Ctx c, double x, double y, double z) {
        Entity e = Dimmake.make(c.world, 42, x, y, z, 0.0, 0.0, 0.0, 0);
        c.world.addEntity(e);
        c.lines.add("oent i:" + c.i + " i:42 d:" + D157.d(x) + " d:" + D157.d(y) + " d:" + D157.d(z) + " d:" + D157.d(0.0) + " d:" + D157.d(0.0) + " d:" + D157.d(0.0) + " i:0");
        return e.networkId;
    }

    /** A minecart's velocity set: {@code mcvel i:tick i:networkId d:vx d:vy d:vz}. */
    void vel(Ctx c, int nid, double vx) {
        Entity e = entity(c, nid);
        e.velocityX = vx;
        e.velocityY = 0.0;
        e.velocityZ = 0.0;
        c.lines.add("mcvel i:" + c.i + " i:" + nid + " d:" + D157.d(vx) + " d:" + D157.d(0.0) + " d:" + D157.d(0.0));
    }

    /** The player's private {@code minecartTravelStartPos} set: {@code mcstart i:tick i:x i:y i:z}. */
    void start(Ctx c, int x, int y, int z) throws Exception {
        java.lang.reflect.Field f = Names.field(net.minecraft.entity.living.player.PlayerEntity.class, "minecartTravelStartPos");
        f.setAccessible(true);
        f.set(c.p, new net.minecraft.util.math.Vec3i(x, y, z));
        c.lines.add("mcstart i:" + c.i + " i:" + x + " i:" + y + " i:" + z);
    }

    void before(Ctx c) throws Exception {
        if (answers.contains(c.i)) {
            // the client answers the server's teleport (the mount, the dismount) with the player's position as the server has it
            PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
        } else {
            standStill(c);
        }
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 4, py, pz - 2, px + 44, py + 4, pz + 8, 0, 0);
            PotionUtil.fill(c, px - 4, py - 1, pz - 2, px + 44, py - 1, pz + 8, 1, 0);
            // a straight east-west rail
            PotionUtil.fill(c, px - 2, py, pz + 4, px + 40, py, pz + 4, 66, 1);
        }
        if (i == 4) cart1 = oent(c, px + 0.5, py, pz + 4.5);
        // ride 1: mount, speed, then the start position 999 blocks behind (the block coordinate changes within a few ticks)
        if (i == 6) {
            interact(c, cart1, 0);
            answers.add(i + 1);
        }
        if (i == 10) vel(c, cart1, 0.4);
        if (i == 16) start(c, MathHelper.floor(c.p.x) - 999, MathHelper.floor(c.p.y), MathHelper.floor(c.p.z));
        // off: the start position is cleared by the player's next tick
        if (i == 50) {
            PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.action(c.p.networkId, 1));
            answers.add(i + 2);
        }
        // ride 2: another cart where the player stands
        if (i == 60) cart2 = oent(c, MathHelper.floor(c.p.x) + 0.5, py, pz + 4.5);
        if (i == 62) {
            interact(c, cart2, 0);
            answers.add(i + 1);
        }
        if (i == 66) vel(c, cart2, 0.4);
        if (i == 80) start(c, MathHelper.floor(c.p.x) - 599, MathHelper.floor(c.p.y) + 640, MathHelper.floor(c.p.z) + 480);
        if (i == 100) {
            PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.action(c.p.networkId, 1));
            answers.add(i + 2);
        }
    }
}
