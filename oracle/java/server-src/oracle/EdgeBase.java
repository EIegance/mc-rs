package oracle;

import java.util.ArrayList;
import java.util.List;

/**
 * The shared part of the P14-P16 edge-case scenarios (pistons, rails, boats) on top of {@link CartBase}: a box around the
 * player whose blocks are compared tick by tick, and a schedule of late block edits.
 *
 * <p>Records: {@code cbox i:x0 i:y0 i:z0 i:x1 i:y1 i:z1} (once, at iteration 1) and, at every iteration {@code i >= 2} that
 * changed anything, {@code cdelta i:i i:n (i:idx i:val){n}}: the cells whose (id | metadata << 12) differs from iteration
 * {@code i - 1}'s (taken before that iteration's edits, so the state after tick {@code i - 2}); the index is
 * {@code ((x - x0) * h + (y - y0)) * d + (z - z0)}. Late edits are {@code cartput} records (flags carried), replayed in file order
 * by the stage driver together with the minecart records.
 */
abstract class EdgeBase extends CartBase {
    int bx0, by0, bz0, bx1, by1, bz1, bw, bh, bd;
    int[] prev;
    /** {tick, x, y, z, id, meta, flags}. */
    final List<int[]> sched = new ArrayList<int[]>();

    int cell(Ctx c, int x, int y, int z) {
        return c.world.getBlock(x, y, z) | (c.world.getBlockMetadata(x, y, z) << 12);
    }

    /** Iteration 1: the box around the player (x +-9, y -2..+7, z -5..+10) and the first snapshot. */
    void box(Ctx c) {
        px = net.minecraft.util.math.MathHelper.floor(c.p.x);
        py = net.minecraft.util.math.MathHelper.floor(c.p.y);
        pz = net.minecraft.util.math.MathHelper.floor(c.p.z);
        bx0 = px - 9;
        bx1 = px + 9;
        by0 = py - 2;
        by1 = py + 7;
        bz0 = pz - 5;
        bz1 = pz + 10;
        bw = bx1 - bx0 + 1;
        bh = by1 - by0 + 1;
        bd = bz1 - bz0 + 1;
        prev = new int[bw * bh * bd];
        snapshot(c, false);
        c.lines.add("cbox i:" + bx0 + " i:" + by0 + " i:" + bz0 + " i:" + bx1 + " i:" + by1 + " i:" + bz1);
    }

    /** Compares the box with the last snapshot (recording the changes when asked) and takes a new one. */
    void snapshot(Ctx c, boolean record) {
        StringBuilder sb = new StringBuilder();
        int n = 0;
        for (int x = bx0; x <= bx1; x++) {
            for (int y = by0; y <= by1; y++) {
                for (int z = bz0; z <= bz1; z++) {
                    int idx = ((x - bx0) * bh + (y - by0)) * bd + (z - bz0);
                    int v = cell(c, x, y, z);
                    if (v != prev[idx]) {
                        n++;
                        sb.append(" i:").append(idx).append(" i:").append(v);
                        prev[idx] = v;
                    }
                }
            }
        }
        if (record && n > 0) c.lines.add("cdelta i:" + c.i + " i:" + n + sb);
    }

    /** Iteration {@code >= 2}, before the iteration's edits. */
    void cdelta(Ctx c) {
        snapshot(c, true);
    }

    /** A late edit at a tick (flags 3). */
    void later(int tick, int x, int y, int z, int id, int meta) {
        sched.add(new int[]{tick, x, y, z, id, meta, 3});
    }

    void laterF(int tick, int x, int y, int z, int id, int meta, int flags) {
        sched.add(new int[]{tick, x, y, z, id, meta, flags});
    }

    /** Runs this tick's scheduled edits, in the order they were added. */
    void runSched(Ctx c) {
        // (the second player logs in at 40 before the hook's edits in the original but after them in the stage driver: an item
        // an edit drops would take another network id, so nothing is edited at tick 40)
        if (c.i == 40) {
            for (int[] e : sched) {
                if (e[0] == 40) e[0] = 41;
            }
            return;
        }
        for (int[] e : sched) {
            if (e[0] == c.i) cartPut(c, e[1], e[2], e[3], e[4], e[5], e[6]);
        }
    }

    /** The usual start of every iteration: the client standing still, the box, the deltas. */
    void begin(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) box(c);
        if (c.i >= 2) cdelta(c);
    }

    /** The client turning (an angles packet). */
    void look(Ctx c, float yaw, float pitch) throws Exception {
        net.minecraft.network.packet.PlayerMovePacket.Angles pk = new net.minecraft.network.packet.PlayerMovePacket.Angles();
        pk.yaw = yaw;
        pk.pitch = pitch;
        pk.onGround = true;
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    /** The client's input packet (strafe, forward, jump, sneak). */
    void input(Ctx c, float side, float forward, boolean jump, boolean sneak) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        java.io.DataOutputStream o = new java.io.DataOutputStream(bo);
        o.writeFloat(side);
        o.writeFloat(forward);
        o.writeBoolean(jump);
        o.writeBoolean(sneak);
        net.minecraft.network.packet.PlayerInputPacket pk = new net.minecraft.network.packet.PlayerInputPacket();
        pk.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    /** A right-click in the air with the held stack (a boat). */
    void useAirWith(Ctx c, int id) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, id, 1, 0, 0.0F, 0.0F, 0.0F));
    }

    /** The client answers the server's teleport with the player's position (as the server has it). */
    void answerTeleport(Ctx c) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
    }

    /** A boat, recorded as {@code eboat i:tick d:x d:y d:z} (replayed by stage/edge.rs). */
    void boat(Ctx c, double x, double y, double z) {
        c.world.addEntity(new net.minecraft.entity.vehicle.BoatEntity(c.world, x, y, z));
        c.lines.add("eboat i:" + c.i + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z));
    }

    /** The network id of the last boat of the world's entity list (-1: none). */
    int lastBoatId(Ctx c) {
        int id = -1;
        for (Object o : c.world.entities) {
            if (o instanceof net.minecraft.entity.vehicle.BoatEntity && !((net.minecraft.entity.Entity) o).removed) id = ((net.minecraft.entity.Entity) o).networkId;
        }
        return id;
    }

    /** The network id of the k-th live boat (-1: none). */
    int boatId(Ctx c, int k) {
        int n = 0;
        for (Object o : c.world.entities) {
            if (o instanceof net.minecraft.entity.vehicle.BoatEntity && !((net.minecraft.entity.Entity) o).removed && n++ == k) return ((net.minecraft.entity.Entity) o).networkId;
        }
        return -1;
    }
}
