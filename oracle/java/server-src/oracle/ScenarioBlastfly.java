package oracle;

import java.util.ArrayList;
import java.util.List;
import java.util.Random;

import net.minecraft.network.packet.ExplosionPacket;
import net.minecraft.network.packet.EntityVelocityPacket;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.network.packet.Packet;

/**
 * Variant "blastfly" (B3, a blast and a client that moves): the first player is a client that sends its position every tick, not one that
 * stands still. The probe plays that client without a window: it adds the velocity of every blast packet (60) the server sent to its own
 * velocity, replaces it by the one of the entity velocity packet (28) of its own entity, and lets the body fly on an obsidian floor by
 * the vanilla formulas (the 0.005 cut-off, the friction 0.54600006F on the floor and 0.91F in the air, gravity 0.08 and 0.98F, the
 * floor stops the fall; the box is moved and the position is its middle); every tick it sends what {@code sendMotionUpdates} would
 * (position and angles when it moved more than 0.03 blocks or every 20 ticks, else the flag), and answers no teleport (the run
 * has none if the server accepts what the formulas give). Primed TNT goes off 2 to 6 blocks from the player, from a different side each
 * time, every 60 ticks from 70; a TNT minecart is set alight beside it at 310. The server's handling of a flying client - the checks of
 * {@code handlePlayerMove}, the fall damage from the client's flags - and the blasts at the places it flew to are compared tick by tick.
 */
final class ScenarioBlastfly extends ScenarioTntcarts {
    static final double SQ = 0.0009;
    final List<Packet> heard = new ArrayList<Packet>();
    boolean tapped;
    // the client's body: the box (x, z), the feet, the velocity
    double bx0, bx1, bz0, bz1, y, floor;
    double[] v = new double[3];
    boolean onGround = true;
    double lastX, lastY, lastZ;
    int sinceSent = 0;
    int teleports;

    long seed() {
        return 7401L;
    }

    int count() {
        return 0;
    }

    double[] p2spot() {
        return new double[]{-6.5, 0.0, 6.5};
    }

    /** The bytes a packet writes (the blast's last twelve are the velocity floats). */
    static byte[] bytes(Packet p) throws java.io.IOException {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        p.write(new java.io.DataOutputStream(bo));
        return bo.toByteArray();
    }

    void hear(Ctx c) {
        PlayerProbe.Fake conn = c.conn;
        conn.tap = new java.util.function.Consumer<Packet>() {
            public void accept(Packet p) {
                heard.add(p);
            }
        };
        tapped = true;
    }

    /** What the client does with the packets it got, then its tick and its movement packet. */
    void client(Ctx c) throws Exception {
        for (Packet p : new ArrayList<Packet>(heard)) {
            if (p instanceof ExplosionPacket) {
                byte[] b = bytes(p);
                java.io.DataInputStream in = new java.io.DataInputStream(new java.io.ByteArrayInputStream(b, b.length - 12, 12));
                v[0] += in.readFloat();
                v[1] += in.readFloat();
                v[2] += in.readFloat();
            } else if (p instanceof EntityVelocityPacket && ((EntityVelocityPacket) p).id == c.p.networkId) {
                EntityVelocityPacket e = (EntityVelocityPacket) p;
                v[0] = e.velocityX / 8000.0;
                v[1] = e.velocityY / 8000.0;
                v[2] = e.velocityZ / 8000.0;
            } else if (p instanceof PlayerMovePacket.PositionAndAngles) {
                teleports++;
                c.lines.add("bteleport i:" + c.i);
            }
        }
        heard.clear();
        for (int k = 0; k < 3; k++) {
            if (Math.abs(v[k]) < 0.005) v[k] = 0.0;
        }
        double friction = (onGround ? 0.54600006F : 0.91F);
        bx0 += v[0];
        bx1 += v[0];
        bz0 += v[2];
        bz1 += v[2];
        double wanted = y + v[1];
        if (wanted < floor) {
            y = floor;
            onGround = v[1] < 0.0;
            v[1] = 0.0;
        } else {
            y = wanted;
            onGround = false;
        }
        v[1] -= 0.08;
        v[1] *= 0.98F;
        v[0] *= friction;
        v[2] *= friction;
        double x = (bx0 + bx1) / 2.0, z = (bz0 + bz1) / 2.0;
        double dx = x - lastX, dy = y - lastY, dz = z - lastZ;
        boolean moved = dx * dx + dy * dy + dz * dz > SQ || sinceSent >= 20;
        sinceSent++;
        if (moved) {
            PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(x, y, y + 1.62, z, c.p.yaw, c.p.pitch, onGround));
            lastX = x;
            lastY = y;
            lastZ = z;
            sinceSent = 0;
        } else {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            new java.io.DataOutputStream(bo).writeBoolean(onGround);
            Packet mv = new PlayerMovePacket();
            mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue(c.conn, c.lines, c.i, mv);
        }
        c.lines.add("bclient i:" + c.i + " d:" + D172.d(x) + " d:" + D172.d(y) + " d:" + D172.d(z) + " d:" + D172.d(v[0]) + " d:" + D172.d(v[1]) + " d:" + D172.d(v[2]) + " z:" + (onGround ? 1 : 0));
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        if (i == 1) {
            box(c);
            rnd = new Random(seed());
            PotionUtil.pinItemRandom(c, 2017L);
            D197.pinEnchantRandom(c, 20171L);
            c.world.getData().setTimeOfDay(15000L);
            c.lines.add("wtime i:1 l:15000");
            hear(c);
            // the client's first packet: where it is
            PlayerProbe.queue(c.conn, c.lines, 1, new PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
            c.world.getGameRules().set("doMobSpawning", "false");
            float half = 0.6F / 2.0F;
            bx0 = c.p.x - half;
            bx1 = c.p.x + half;
            bz0 = c.p.z - half;
            bz1 = c.p.z + half;
            y = c.p.y;
            floor = c.p.y;
            lastX = c.p.x;
            lastY = c.p.y;
            lastZ = c.p.z;
        } else if (i >= 2) {
            cdelta(c);
            client(c);
        }
        if (i == 2) {
            stage(c);
            fill(c, px - 40, py, pz - 40, px + 40, py + 14, pz + 40, 0);
            fill(c, px - 40, py - 1, pz - 40, px + 40, py - 1, pz + 40, 49);
        }
        if (i == 3) resist(c, 0, c.p);
        if (i >= 4 && i % 3 == 0) heal1(c);
        second(c);
        if (i == 6) {
            mob(c, 90, px + 0.5 + 6.0, py, pz + 0.5 + 1.0, 90.0F);
            mob(c, 91, px + 0.5 - 5.0, py, pz + 0.5 - 3.0, 0.0F);
        }
        // a blast every 60 ticks, from the side the player was not hit from last
        int[][] sides = {{1, 0}, {0, 1}, {-1, 0}, {0, -1}, {1, 1}, {-1, -1}};
        if (i >= 70 && (i - 70) % 60 == 0 && i < 300) {
            int[] s = sides[((i - 70) / 60) % sides.length];
            tnt(c, c.p.x + s[0], py, c.p.z + s[1], 2, false);
        }
        if (i == 310) {
            cart(c, 3, c.p.x + 2.5, py, c.p.z - 1.0);
            cartPut(c, net.minecraft.util.math.MathHelper.floor(c.p.x + 2.5), py, net.minecraft.util.math.MathHelper.floor(c.p.z - 1.0), 51, 0, 2);
        }
        if (i == 69 || i == 129 || i == 189 || i == 249 || i == 309) heal1(c);
    }

    @Override
    boolean poolStats() {
        return true;
    }
}
