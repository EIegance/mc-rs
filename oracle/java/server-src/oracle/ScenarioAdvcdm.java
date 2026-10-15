package oracle;

import net.minecraft.network.packet.CustomPayloadPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "advcdm" (REVIEW_2026-10-15 3.1: the {@code MC|AdvCdm} plugin channel, the command block editor) on a server with
 * {@code enable-command-block=true} and {@code op-permission-level=2} (the least the editor asks for). Two command blocks and a stone block on the stage. A survival player who is no operator
 * sends the payload ("advMode.notAllowed"), then an operator in survival ("advMode.notAllowed"), then an operator in creative
 * mode: a command for block A ("advMode.setCommand.success"; the block and its block entity are sent to the watcher), the
 * stone block's position and one out of the world's height (nothing), payloads the server cannot read (a string of 257
 * characters, a negative length, three ints only, two ints, an empty payload: nothing), a command with characters the chat
 * JSON escapes, a command of the longest length (256) and an empty one. The saved chunk is recorded ({@code bechunk}) after
 * the first command and at the end. The second player does not join.
 */
class ScenarioAdvcdm extends StageMode {
    boolean secondPlayer() {
        return false;
    }

    /** x, y, z and the string as the client's editor writes them (Packet.writeString: a short length, then the chars). */
    void payload(Ctx c, int x, int y, int z, String s) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        java.io.DataOutputStream o = new java.io.DataOutputStream(bo);
        o.writeInt(x);
        o.writeInt(y);
        o.writeInt(z);
        o.writeShort(s.length());
        o.writeChars(s);
        raw(c, bo.toByteArray());
    }

    void raw(Ctx c, byte[] data) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, new CustomPayloadPacket("MC|AdvCdm", data));
    }

    static String repeat(String s, int n) {
        StringBuilder b = new StringBuilder();
        for (int k = 0; k < n; k++) b.append(s);
        return b.toString();
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        standStill(c);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            put(c, px - 1, py, pz + 2, 137, 0);
            put(c, px + 1, py, pz + 2, 137, 0);
            put(c, px + 3, py, pz + 2, 1, 0);
        }
        if (i < 4) return;
        int ax = px - 1, bx = px + 1, sx = px + 3, z = pz + 2;
        // not an operator, survival
        if (i == 4) payload(c, ax, py, z, "say not an op");
        // an operator (the console's op takes effect at the end of tick 5), survival
        if (i == 5) c.server.queueCommand("op probe", c.server);
        if (i == 5) c.lines.add("console i:5 u:" + hex("op probe"));
        if (i == 8) payload(c, ax, py, z, "say survival");
        if (i == 10) gameMode(c, 1);
        // an operator in creative mode: the command is set
        if (i == 12) payload(c, ax, py, z, "say hello");
        if (i == 13) saveChunk(c, (px - 1) >> 4, z >> 4);
        // a position without a command block, and one out of the world
        if (i == 14) payload(c, sx, py, z, "say stone");
        if (i == 16) payload(c, ax, 300, z, "say high");
        if (i == 17) payload(c, ax, -5, z, "say low");
        // payloads the server cannot read
        if (i == 18) payload(c, ax, py, z, repeat("a", 257));
        if (i == 20) {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            java.io.DataOutputStream o = new java.io.DataOutputStream(bo);
            o.writeInt(ax);
            o.writeInt(py);
            o.writeInt(z);
            o.writeShort(-1);
            raw(c, bo.toByteArray());
        }
        if (i == 22) {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            java.io.DataOutputStream o = new java.io.DataOutputStream(bo);
            o.writeInt(ax);
            o.writeInt(py);
            o.writeInt(z);
            raw(c, bo.toByteArray());
        }
        if (i == 24) {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            java.io.DataOutputStream o = new java.io.DataOutputStream(bo);
            o.writeInt(ax);
            o.writeInt(py);
            raw(c, bo.toByteArray());
        }
        if (i == 26) raw(c, new byte[0]);
        // a string that is cut short (the length says 5, two chars follow)
        if (i == 27) {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            java.io.DataOutputStream o = new java.io.DataOutputStream(bo);
            o.writeInt(ax);
            o.writeInt(py);
            o.writeInt(z);
            o.writeShort(5);
            o.writeChars("ab");
            raw(c, bo.toByteArray());
        }
        // characters the chat JSON escapes (quotes, backslash, <>&'=, a tab, an accent, the euro sign, a surrogate pair)
        if (i == 28) payload(c, bx, py, z, "say \"q\" \\ <a&b>'=\té€😀");
        // the longest string, and the empty one
        if (i == 30) payload(c, ax, py, z, repeat("0123456789abcdef", 16));
        if (i == 32) payload(c, bx, py, z, "");
        if (i == 34) saveChunk(c, (px - 1) >> 4, z >> 4);
    }

    static String hex(String line) {
        StringBuilder u = new StringBuilder();
        for (int k = 0; k < line.length(); k++) u.append(String.format("%04x", (int) line.charAt(k)));
        return u.toString();
    }
}
