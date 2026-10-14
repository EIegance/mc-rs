package oracle;

import net.minecraft.network.packet.ChatMessagePacket;
import net.minecraft.network.packet.CommandSuggestionsPacket;

/**
 * The shared part of the D208 command scenarios (cmds, cmds2, cmds3): the chat packet (3), the console queue and the
 * tab-completion packet (203). The static {@code Item.random} (the stacks {@code give} throws) and {@code Collections.shuffle}'s
 * Random (the selector {@code @r}) are pinned at tick 1. The second player (joined at 40) confirms its login teleport at 41.
 * Console lines are recorded as {@code console i:tick u:<UTF-16 hex>} (the Rust test queues them like
 * {@code DedicatedServer.queueCommand}), stacks put in the inventory as {@code give i:tick i:slot i:id i:count i:damage i:0}.
 */
abstract class CmdBase extends StageMode {
    void console(Ctx c, int tick, String line) {
        if (c.i != tick) return;
        c.server.queueCommand(line, c.server);
        StringBuilder u = new StringBuilder("u:");
        for (int k = 0; k < line.length(); k++) u.append(String.format("%04x", (int) line.charAt(k)));
        c.lines.add("console i:" + c.i + " " + u);
    }

    /** probe's chat line (a command when it starts with a slash). */
    void chat(Ctx c, int tick, String line) throws Exception {
        if (c.i == tick) PlayerProbe.queue(c.conn, c.lines, c.i, new ChatMessagePacket(line));
    }

    void chat2(Ctx c, int tick, String line) throws Exception {
        if (c.i == tick) PlayerProbe.queue2(c.conn2, c.lines, c.i, new ChatMessagePacket(line));
    }

    /** The tab-completion request (packet 203). */
    void suggest(Ctx c, int tick, String line) throws Exception {
        if (c.i == tick) PlayerProbe.queue(c.conn, c.lines, c.i, new CommandSuggestionsPacket(line));
    }

    void suggest2(Ctx c, int tick, String line) throws Exception {
        if (c.i == tick) PlayerProbe.queue2(c.conn2, c.lines, c.i, new CommandSuggestionsPacket(line));
    }

    /** A stack straight into probe's inventory slot (recorded as {@code give}). */
    void stack(Ctx c, int tick, int slot, int id, int count, int damage) {
        if (c.i == tick) give(c, slot, id, count, damage);
    }

    /** The common start: both players stand still, Random pins at 1, the second confirms its teleport at 41. */
    void start(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            PotionUtil.pinItemRandom(c, 208);
            try {
                java.lang.reflect.Field f = java.util.Collections.class.getDeclaredField("r");
                f.setAccessible(true);
                f.set(null, new java.util.Random(2080));
            } catch (ReflectiveOperationException e) {
                throw new RuntimeException(e);
            }
            c.lines.add("shufflerandom l:2080");
        }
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
    }
}
