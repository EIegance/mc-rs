package oracle;

import net.minecraft.block.entity.CommandBlockBlockEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "cmdblock2" (S6): command blocks on a server with {@code enable-command-block=false}. The command of the block is
 * set by the probe itself ({@code setCommand} and {@code notifyBlockChanged}, recorded as
 * {@code cbcmd i:tick i:x i:y i:z u:<UTF-16 hex>}: the editor's payload is refused on such a server). The block is powered
 * (a redstone block above it, on and off, twice): the tick runs, the command does not ({@code CommandBlockBlockEntity.run}
 * returns 0), the success count stays 0 and the comparator beside it reads nothing. A stone placed and removed beside the block
 * (the neighbour update) and the success count written to the saved chunk ({@code bechunk}).
 */
final class ScenarioCmdblock2 extends CmdBase {
    int cx, cy, cz;

    void cbcmd(Ctx c, int x, int y, int z, String s) {
        CommandBlockBlockEntity be = (CommandBlockBlockEntity) c.world.getBlockEntity(x, y, z);
        be.setCommand(s);
        c.world.notifyBlockChanged(x, y, z);
        StringBuilder u = new StringBuilder("u:");
        for (int k = 0; k < s.length(); k++) u.append(String.format("%04x", (int) s.charAt(k)));
        c.lines.add("cbcmd i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " " + u);
    }

    void late(Ctx c, int x, int y, int z, int id, int meta) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, 3);
        c.lines.add("putlate i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:3");
    }

    void before(Ctx c) throws Exception {
        start(c);
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            cx = px + 1;
            cy = py;
            cz = pz + 2;
            fill(c, px - 3, py, pz + 1, px + 3, py + 3, pz + 4, 0);
            fill(c, px - 3, py - 1, pz + 1, px + 3, py - 1, pz + 4, 1);
            put(c, cx, cy, cz, 137, 0);
            put(c, cx - 1, cy, cz, 149, 3);
            put(c, cx - 2, cy, cz, 123, 0);
        }
        console(c, 3, "op probe");
        if (i == 5) gameMode(c, 1);
        if (i < 6) return;
        if (i == 6) cbcmd(c, cx, cy, cz, "say hi");
        if (i == 8) saveChunk(c, cx >> 4, cz >> 4);
        if (i == 10 || i == 30) late(c, cx, cy + 1, cz, 152, 0);
        if (i == 14 || i == 34) late(c, cx, cy + 1, cz, 0, 0);
        if (i == 20) late(c, cx + 1, cy, cz, 1, 0);
        if (i == 21) late(c, cx + 1, cy, cz, 0, 0);
        if (i == 40) saveChunk(c, cx >> 4, cz >> 4);
    }
}
