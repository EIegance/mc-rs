package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "contraption" (D175): two redstone builds.
 * A: the wiki's "simplest 1x2 piston door" (https://minecraft.wiki/w/Tutorials/Piston_uses): two stacked horizontal
 * pistons, a block next to the top piston with a lever on it (the bottom piston is powered quasi-connected through the
 * block above-beside it), here with stone plugs in front that the pistons push.
 * B: a 4x3 dust ring with two repeaters (a pulse circulates), a lever pulsing it, feeding a lamp and a sticky piston
 * (via dust) that pulls a stone block back and pushes it out again.
 * Every tick the (id | meta << 12) of each cell of the area is recorded as {@code cstate i:tick i:v ...}.
 */
final class ScenarioContraption extends Scenario {
    int px, py, pz;

    void put(Ctx c, int x, int y, int z, int id, int meta) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("put i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta);
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("fill i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    void click(Ctx c, int x, int y, int z, int face) throws Exception {
        ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, y, z, face, held == null ? -1 : held.id, held == null ? 0 : held.size, 0, 0.5F, 0.5F, 0.0F));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 7, py, pz + 1, px + 7, py + 4, pz + 8, 0);
            fill(c, px - 7, py - 1, pz + 1, px + 7, py - 1, pz + 8, 1);
            // A: two pistons facing east, plugs in front, a block beside the top piston with a lever on its east face
            put(c, px - 5, py, pz + 2, 33, 5);
            put(c, px - 5, py + 1, pz + 2, 33, 5);
            put(c, px - 4, py, pz + 2, 1, 0);
            put(c, px - 4, py + 1, pz + 2, 1, 0);
            put(c, px - 5, py + 1, pz + 3, 1, 0);
            put(c, px - 4, py + 1, pz + 3, 69, 1);
            // B: the ring (x px..px+3, z pz+4..pz+6), flowing clockwise: east on the north row, west on the south row
            for (int x = 0; x <= 3; x++) {
                put(c, px + x, py, pz + 4, 55, 0);
                put(c, px + x, py, pz + 6, 55, 0);
            }
            put(c, px, py, pz + 5, 55, 0);
            put(c, px + 3, py, pz + 5, 55, 0);
            put(c, px + 1, py, pz + 4, 93, 3 | 4);
            put(c, px + 2, py, pz + 6, 93, 1 | 8);
            // the lever block beside the ring's north-west corner
            put(c, px, py, pz + 3, 1, 0);
            put(c, px - 1, py, pz + 3, 69, 2);
            // the lamp east of the ring
            put(c, px + 4, py, pz + 5, 55, 0);
            put(c, px + 5, py, pz + 5, 123, 0);
            // a sticky piston west of the ring's west side, a stone block in front of it
            put(c, px - 1, py, pz + 5, 55, 0);
            put(c, px - 2, py, pz + 5, 29, 4);
            put(c, px - 3, py, pz + 5, 1, 0);
        }
        if (c.i >= 2) {
            int[] on = {20, 24, 60, 61, 100, 101, 102};
            for (int t : on) if (c.i == t) click(c, px - 4, py + 1, pz + 3, 4);
            int[] ring = {30, 32, 150, 151, 220, 222, 223, 224};
            for (int t : ring) if (c.i == t) click(c, px - 1, py, pz + 3, 4);
            StringBuilder sb = new StringBuilder("cstate i:" + c.i);
            for (int y = py; y <= py + 2; y++) for (int z = pz + 2; z <= pz + 7; z++) for (int x = px - 7; x <= px + 7; x++) {
                sb.append(" i:").append(c.world.getBlock(x, y, z) | (c.world.getBlockMetadata(x, y, z) << 12));
            }
            c.lines.add(sb.toString());
        }
    }
}
