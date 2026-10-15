package oracle;

/**
 * Variant "cmds6" (D208 mutant kills): {@code /defaultgamemode} on a server with {@code force-gamemode=true}: every player is put in the
 * new game mode and its fall distance is reset (probe is made to fall 7 blocks' worth before the command and kept off the ground by a
 * not-on-ground move packet, so the reset shows). The second player joins at 40 in the default game mode.
 */
final class ScenarioCmds6 extends CmdBase {
    void startNoStand(Ctx c) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        new java.io.DataOutputStream(bo).writeBoolean(false);
        net.minecraft.network.packet.Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
        mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        PlayerProbe.queue(c.conn, c.lines, c.i, mv);
    }

    void fallInject(Ctx c) {
        c.p.fallDistance = 7.0F;
        c.lines.add("fall i:" + c.i + " f:" + Integer.toHexString(Float.floatToRawIntBits(7.0F)));
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        if (i == 10 || i == 20 || i == 50) {
            // the command first, then a move that is not on the ground (a standStill packet would land the fall)
            chat(c, i, i == 10 ? "/defaultgamemode creative" : i == 20 ? "/defaultgamemode survival" : "/defaultgamemode adventure");
            fallInject(c);
            startNoStand(c);
        } else {
            start(c);
        }
        console(c, 3, "op probe");
        chat(c, 5, "/defaultgamemode");
        chat(c, 6, "/gamemode 0");
        console(c, 45, "op probe2");
        chat(c, 46, "/defaultgamemode creative");
        chat(c, 47, "/defaultgamemode 0");
        chat(c, 55, "/gamemode 1 probe");
    }
}
