package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "betweendrop" (D151): a block set between ticks that drops an item (the skull's onRemoved, a skull without
 * the bit-8 flag), compared with the same drop made inside a tick (a torch mined by the bare hand, an instant block).
 * One player stands still; a second player joins at 40 and watches the rest.
 *
 * <p>Tick 2: a stone floor (y = py - 1) and an air stage (y = py .. py + 2) over x = px - 3 .. px + 3, z = pz + 1 .. pz + 4;
 * skulls A (px - 2, pz + 1) and C (px - 1, pz + 3) and D (px, pz + 4) with metadata 1 (their drop is the skull item),
 * skull B (px + 2, pz + 1) with metadata 9 (the bit-8 flag: nothing dropped), torches T1 (px + 1, pz + 2) and T2
 * (px - 2, pz + 3) standing on the floor (metadata 5). Tick 10: A becomes air (a drop between ticks). Tick 15: C becomes
 * stone (a drop between ticks, a provider replaced by another block). Tick 20: T1 mined by the bare hand (a drop inside
 * the tick, instant). Tick 45: D becomes air (a drop between ticks, with the second player watching). Tick 50: B becomes
 * air (no drop). Tick 55: T2 mined by the bare hand (a drop inside the tick, watched).
 *
 * <p>Every block set is recorded as {@code put i:tick i:x i:y i:z i:id i:meta} (flags 2, applied by the Rust test at that
 * tick, before it, in order); the hand actions are the client's packets (clientpkt, queued by the test at their ticks).
 */
final class ScenarioBetweendrop extends Scenario {
    int px, py, pz;

    void put(Ctx c, int x, int y, int z, int id, int meta) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("put i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            for (int x = px - 3; x <= px + 3; x++) {
                for (int z = pz + 1; z <= pz + 4; z++) {
                    put(c, x, py - 1, z, 1, 0);
                    for (int y = py; y <= py + 2; y++) put(c, x, y, z, 0, 0);
                }
            }
            put(c, px - 2, py, pz + 1, 144, 1);
            put(c, px + 2, py, pz + 1, 144, 9);
            put(c, px - 1, py, pz + 3, 144, 1);
            put(c, px, py, pz + 4, 144, 1);
            put(c, px + 1, py, pz + 2, 50, 5);
            put(c, px - 2, py, pz + 3, 50, 5);
        }
        if (c.i == 10) put(c, px - 2, py, pz + 1, 0, 0);
        if (c.i == 15) put(c, px - 1, py, pz + 3, 1, 0);
        if (c.i == 20) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(0, px + 1, py, pz + 2, 1));
        if (c.i == 45) put(c, px, py, pz + 4, 0, 0);
        if (c.i == 50) put(c, px + 2, py, pz + 1, 0, 0);
        if (c.i == 55) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(0, px - 2, py, pz + 3, 1));
    }
}
