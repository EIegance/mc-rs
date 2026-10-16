package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "advcdm2" (REVIEW_2026-10-15 3.1): the {@code MC|AdvCdm} plugin channel on a server without command blocks
 * ({@code enable-command-block} is false, the default): every payload is answered with "advMode.notEnabled", whoever sends it
 * and whatever it says (a survival player, an operator in creative mode, an unreadable payload), and the command block keeps
 * its (empty) command. The saved chunk is recorded at the end.
 */
final class ScenarioAdvcdm2 extends ScenarioAdvcdm {
    void before(Ctx c) throws Exception {
        int i = c.i;
        standStill(c);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            put(c, px - 1, py, pz + 2, 137, 0);
        }
        if (i < 4) return;
        int ax = px - 1, z = pz + 2;
        if (i == 4) payload(c, ax, py, z, "say not an op");
        if (i == 5) c.server.queueCommand("op probe", c.server);
        if (i == 5) c.lines.add("console i:5 u:" + hex("op probe"));
        if (i == 8) gameMode(c, 1);
        if (i == 10) payload(c, ax, py, z, "say hello");
        if (i == 12) raw(c, new byte[0]);
        if (i == 14) payload(c, ax, py, z, repeat("a", 257));
        if (i == 16) saveChunk(c, (px - 1) >> 4, z >> 4);
    }
}
