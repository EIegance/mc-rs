package oracle;

/**
 * Variant "leftdragon" (D225): an ender dragon whose target dies and respawns. The {@link ScenarioEndenter} journey to the End;
 * the player is killed there 30 ticks after its arrival ({@code pkill i:tick z:taken}: out-of-world damage; the dragon, which
 * picks a player of the End's list as its target, holds the object of the player) and its client asks to respawn 40 ticks
 * later ({@code respawned}): the old object leaves the End and the dragon's {@code target} is a player that left the world. 140 ticks.
 */
final class ScenarioLeftdragon extends ScenarioEndenter {
    boolean requested = false;
    int respawnTick = -1;

    void endTick(Ctx c, int since) throws Exception {
        if (since == 30 && !requested) {
            boolean took = c.p.takeDamage(net.minecraft.entity.damage.DamageSource.OUT_OF_WORLD, 100.0F);
            c.lines.add("pkill i:" + c.i + " z:" + (took ? 1 : 0));
        }
        if (since == 70 && !requested) {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            new java.io.DataOutputStream(bo).writeByte(1);
            net.minecraft.network.packet.Packet cs = new net.minecraft.network.packet.ClientStatusPacket();
            cs.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue(c.conn, c.lines, c.i, cs);
            requested = true;
        }
    }

    void endStep(Ctx c, int since) throws Exception {
        if (!requested) {
            step(c, 0, 0, true);
            return;
        }
        if (respawnTick < 0) {
            respawnTick = c.i;
            c.lines.add("respawned i:" + c.i);
            return;
        }
        // the new player (the probe's own object is the old one): the client answers its teleport, then stands
        net.minecraft.entity.living.player.PlayerEntity np = (net.minecraft.entity.living.player.PlayerEntity) c.server.worlds[0].players.get(0);
        PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(np.x, np.y, np.y + 1.62, np.z, np.yaw, np.pitch, c.i > respawnTick + 1));
    }
}
