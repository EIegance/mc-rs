package oracle;

/**
 * Variant "hardcore" (S4, suite worldhardcore with {@code hardcore=true} on a new world): the login packets carry the hardcore flag and
 * difficulty 3, and a player that dies and asks to respawn ({@code ClientStatusPacket} 1) is not respawned: on a dedicated server the name is
 * banned ("Death in Hardcore", recorded in banned-players.txt) and the player kicked with "You have died. Game over, man, it's game over!".
 * The first player is killed with {@code /kill} at 10 (an operator since 3) and asks to respawn at 35; the second (joined at 40, made an
 * operator at 41) is killed at 60 and asks at 90. The server's flag is recorded as {@code hcprop} (the Rust test sets it before the first login);
 * both ban lists as they stand at the end are recorded ({@code file}).
 */
final class ScenarioHardcore extends CmdBase {
    void respawn(Ctx c, int tick, boolean two) throws Exception {
        if (c.i != tick) return;
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        new java.io.DataOutputStream(bo).writeByte(1);
        net.minecraft.network.packet.Packet cs = new net.minecraft.network.packet.ClientStatusPacket();
        cs.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        if (two) PlayerProbe.queue2(c.conn2, c.lines, c.i, cs);
        else PlayerProbe.queue(c.conn, c.lines, c.i, cs);
    }

    void before(Ctx c) throws Exception {
        start(c);
        int i = c.i;
        if (i == 1 && c.server.getWorld(0).getData().isHardcore()) c.lines.add("hcprop");
        console(c, 3, "op probe");
        chat(c, 10, "/kill");
        respawn(c, 35, false);
        console(c, 41, "op probe2");
        chat2(c, 60, "/kill");
        respawn(c, 90, true);
        if (i == 120) SProbe.fileRecord(c, "banned-players.txt");
    }
}
