package oracle;

import net.minecraft.network.packet.ChatMessagePacket;

/**
 * Variant "portal2pcmd" (D208 mutant kills): the "portal2p" scenario (the first player goes through the portal and stays in the
 * Nether, the second stands in the overworld) with the second player made an operator by the console at 45 and target selectors
 * run by him at 150 .. 156 while the first one is in the Nether: {@code @a} without arguments reaches every dimension, an argument
 * that is a position or a radius ({@code x}, {@code y}, {@code z}, {@code r}, {@code rm}) restricts the search to the sender's
 * dimension. The console line is recorded as {@code console i:tick u:<UTF-16 hex>}.
 */
final class ScenarioPortal2pcmd extends ScenarioPortal2p {
    void console(Ctx c, int tick, String line) {
        if (c.i != tick) return;
        c.server.queueCommand(line, c.server);
        StringBuilder u = new StringBuilder("u:");
        for (int k = 0; k < line.length(); k++) u.append(String.format("%04x", (int) line.charAt(k)));
        c.lines.add("console i:" + c.i + " " + u);
    }

    void chat2(Ctx c, int tick, String line) throws Exception {
        if (c.i == tick) PlayerProbe.queue2(c.conn2, c.lines, c.i, new ChatMessagePacket(line));
    }

    void before(Ctx c) throws Exception {
        super.before(c);
        console(c, 45, "op probe2");
        chat2(c, 150, "/say @a");
        chat2(c, 151, "/say @a[x=0]");
        chat2(c, 152, "/say @a[y=0]");
        chat2(c, 153, "/say @a[z=0]");
        chat2(c, 154, "/say @a[r=1000]");
        chat2(c, 155, "/say @a[rm=0]");
        chat2(c, 156, "/say @a[l=0]");
    }
}
