package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "endportalfly" (D230, play-test 2 item 6): a creative player flies over a 3 x 3 plate of end portal blocks
 * (the floor, an overworld stage) in passes along x at feet heights 5, 4, 3, 2, 1, 0.5 and 0 above the plate's cell top
 * (the client's position packets, 0.5 a tick, the height changed in one step between passes).
 * {@code EndPortalBlock.onEntityCollision} (entity.changeDimension(1)) fires only when the player's box (shrunk by 0.001)
 * overlaps the 1-high cell of a portal block, i.e. with the feet below the cell's top: none of these passes does (the
 * entering itself is ScenarioEndtransfer's). At 3 the player becomes creative, at 5 it sends the flying flag (packet 202: the
 * server only applies gravity to a player that is not flying - without the flag the server's player falls up to 3.9 blocks
 * between two of the client's packets and touches the portal from above). A second player watches from 40.
 */
final class ScenarioEndportalfly extends StageMode {
    static final double[] H = {5, 4, 3, 2, 1, 0.5, 0};
    static final int PASS = 18;
    static final int START = 8;

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) PotionUtil.pinItemRandom(c, 231);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 8, py, pz + 1, px + 8, py + 8, pz + 5, 0);
            fill(c, px - 8, py - 1, pz + 1, px + 8, py - 1, pz + 5, 1);
            for (int x = px - 1; x <= px + 1; x++) for (int z = pz + 2; z <= pz + 4; z++) put(c, x, py - 1, z, 119, 0);
        }
        if (c.i == 3) gameMode(c, 1);
        if (c.i == 5) {
            // the client's double jump: PlayerAbilitiesPacket with the flying flag (the server needs it: a player that is not
            // flying falls between the client's packets, and the fall's checkBlockCollisions touches what is 3-4 blocks below)
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            java.io.DataOutputStream out = new java.io.DataOutputStream(bo);
            out.writeByte(1 | 2 | 4 | 8);
            out.writeFloat(0.05F);
            out.writeFloat(0.1F);
            net.minecraft.network.packet.Packet ab = new net.minecraft.network.packet.PlayerAbilitiesPacket();
            ab.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue(c.conn, c.lines, c.i, ab);
        }
        int k = c.i - START;
        if (k >= 0 && k < H.length * PASS) {
            int pass = k / PASS;
            int step = k % PASS;
            double x = px + 0.5 - 4.0 + 0.5 * step;
            double y = py + H[pass];
            double z = pz + 3.5;
            PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(x, y, y + 1.62, z, c.p.yaw, c.p.pitch, false));
        }
    }
}
