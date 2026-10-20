package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "np8far" (NP8, T10b): block entities that are put on the pending list while the world's block entities tick, far from the spawn
 * ({@link ScenarioNp8world}'s case 5: a stone block arrives between two comparators that read chests whose block entities were removed, so
 * that {@code getBlockEntity} makes them from nothing and {@code setBlockEntity} puts them on the pending list; at the end of the loop each one
 * that is in its chunk is told to the players with {@code notifyBlockChanged}). Here the stage is 700 blocks east of the spawn, a flat stone
 * platform at y 199 in the air over the natural terrain, and the chunk of a position is not the chunk its coordinate halved gives: the
 * chunk {@code x >> 5} of the stage is outside the 25 x 25 chunks the world keeps in memory round its spawn and outside the ring the player
 * keeps loaded, so it is not loaded. The operator (console {@code op probe}) is a creative flier (game mode at 4, the flying flag at 6) and
 * teleports at 8 to (spawn x + 700, 205, spawn z). No second player.
 *
 * <p>The stage is built at 100 and the piston is triggered at 120: the server sends the 441 chunks round the new position five a tick (from the
 * client's answer to the teleport at 9), and only the chunks the client has got are told of a block change.
 *
 * <p>Records: {@code console}, the chat commands as {@code clientpkt}, {@code putlate}, {@code n8rmbe i:tick i:x i:y i:z}, {@code itemrandom}.
 * 140 ticks.
 */
final class ScenarioNp8far extends CmdBase {
    static final int TRIGGER = 120;
    final java.util.Set<Integer> hashed = new java.util.HashSet<Integer>();

    boolean secondPlayer() {
        return false;
    }

    void late(Ctx c, int x, int y, int z, int id, int meta, int flags) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("putlate i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:" + flags);
    }

    void rmbe(Ctx c, int x, int y, int z) {
        c.world.removeBlockEntity(x, y, z);
        c.lines.add("n8rmbe i:" + c.i + " i:" + x + " i:" + y + " i:" + z);
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        // (the client answers the teleport of 8 with the position the server gave it: only then does the server move the player's chunk
        // watchers to the new place and send him the chunks round it)
        if (i == 9) {
            PlayerProbe.queue(c.conn, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, false));
        } else {
            standStill(c);
        }
        D167.hashes(c, hashed);
        if (i == 1) PotionUtil.pinItemRandom(c, 208);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
        }
        console(c, 3, "op probe");
        chat(c, 4, "/gamemode 1");
        if (i == 6) {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            java.io.DataOutputStream out = new java.io.DataOutputStream(bo);
            out.writeByte(1 | 2 | 4 | 8);
            out.writeFloat(0.05F);
            out.writeFloat(0.1F);
            net.minecraft.network.packet.Packet ab = new net.minecraft.network.packet.PlayerAbilitiesPacket();
            ab.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue(c.conn, c.lines, c.i, ab);
        }
        chat(c, 8, "/tp probe " + (px + 700) + " 205 " + pz);
        int ox = px + 703, oz = pz + 6, y = 200;
        if (i == 100) {
            // the platform and the stage of case 5
            for (int x = ox - 1; x <= ox + 3; x++) for (int z = oz - 3; z <= oz + 3; z++) late(c, x, y - 1, z, 1, 0, 2);
            late(c, ox, y, oz, 33, 5, 2);
            late(c, ox + 1, y, oz, 1, 0, 2);
            late(c, ox + 2, y, oz + 1, 149, 0, 2);
            late(c, ox + 2, y, oz + 2, 54, 2, 2);
            late(c, ox + 2, y, oz - 1, 149, 2, 2);
            late(c, ox + 2, y, oz - 2, 54, 3, 2);
        }
        if (i == TRIGGER - 1) {
            rmbe(c, ox + 2, y, oz + 2);
            rmbe(c, ox + 2, y, oz - 2);
        }
        if (i == TRIGGER) late(c, ox - 1, y, oz, 152, 0, 3);
    }
}
