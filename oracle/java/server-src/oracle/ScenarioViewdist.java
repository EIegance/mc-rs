package oracle;

/**
 * Variant "viewdist" (S4, suites worldview3 and worldview7 with {@code view-distance} 3 and 7): the chunk radius around a
 * player ({@code DedicatedPlayerManager.viewDistance}, which {@code ChunkMap} refuses outside 3 to 15) decides which chunks the login sends
 * and which a player walking sends. The first player walks east 0.4 a tick from 5 to 100 (a move packet each tick), the second joins
 * at 40 and stands. The radius is recorded as {@code viewdist i:N} (the Rust test builds its chunk map with it).
 */
final class ScenarioViewdist extends CmdBase {
    void before(Ctx c) throws Exception {
        int i = c.i;
        if (i == 1) c.lines.add("viewdist i:" + c.server.getPlayerManager().getChunkViewDistance());
        if (i >= 5 && i < 100) {
            PlayerProbe.queue(c.conn, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x + 0.4, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
            // (the second player stands and confirms its login teleport as the commands scenarios do)
            if (i == 41) {
                net.minecraft.entity.living.player.PlayerEntity p2 = ScenarioPvp.second(c);
                PlayerProbe.queue2(c.conn2, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p2.x, p2.y, p2.y + 1.62, p2.z, p2.yaw, p2.pitch, true));
            }
            if (i >= 42) {
                java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                new java.io.DataOutputStream(bo).writeBoolean(true);
                net.minecraft.network.packet.Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
                mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
                PlayerProbe.queue2(c.conn2, c.lines, i, mv);
            }
        } else {
            start(c);
        }
    }
}
