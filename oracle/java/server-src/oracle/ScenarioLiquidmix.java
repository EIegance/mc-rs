package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "liquidmix" (D233, play-test 2 item 1): water and lava meeting. Four rows of eight stone-walled boxes five blocks
 * ahead of the player, one per lava metadata 0..7 (flowing lava, id 10): A water source beside the lava (placed with
 * flags 3: the lava's neighborChanged runs checkBlockCollisions: metadata 0 obsidian, 1..4 cobblestone, 5..7 only the
 * fizz), B water source above it, C lava above a water source (the flowing lava's tick turns the water below into stone),
 * D a lava source beside flowing water of metadata 0..7. Every block set is recorded as {@code setb i:tick x y z id meta
 * flags} and replayed by the Rust test.
 */
final class ScenarioLiquidmix extends Scenario {
    int px, py, pz, cx, cz;

    void setb(Ctx c, int x, int y, int z, int id, int meta, int flags) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("setb i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:" + flags);
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) setb(c, x, y, z, id, 0, 2);
    }

    static int sx(int cx, int k) {
        return cx - 12 + 3 * k;
    }

    void box(Ctx c, int sx, int z0) {
        fill(c, sx - 1, py, z0 - 1, sx + 1, py + 3, z0 - 1, 1);
        fill(c, sx - 1, py, z0 + 2, sx + 1, py + 3, z0 + 2, 1);
        fill(c, sx - 1, py, z0, sx - 1, py + 3, z0 + 1, 1);
        fill(c, sx + 1, py, z0, sx + 1, py + 3, z0 + 1, 1);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            cx = px;
            cz = pz + 5;
            fill(c, cx - 14, py - 3, cz - 2, cx + 12, py + 6, cz + 14, 0);
            fill(c, cx - 14, py - 3, cz - 2, cx + 12, py - 1, cz + 14, 1);
            for (int r = 0; r < 4; r++) {
                for (int k = 0; k < 8; k++) {
                    int x = sx(cx, k), z0 = cz + 4 * r;
                    box(c, x, z0);
                    if (r == 3) setb(c, x, py, z0, 11, 0, 2);
                    else if (r != 2) setb(c, x, py, z0, 10, k, 2);
                    if (r == 2) setb(c, x, py, z0 + 1, 9, 0, 2);
                }
            }
        }
        if (i == 6) {
            for (int k = 0; k < 8; k++) {
                int x = sx(cx, k);
                setb(c, x, py, cz + 1, 9, 0, 3);
                setb(c, x, py + 1, cz + 4, 9, 0, 3);
                setb(c, x, py, cz + 13, 8, k, 3);
            }
        }
        if (i == 8) {
            for (int k = 0; k < 8; k++) setb(c, sx(cx, k), py + 1, cz + 9, 10, k, 3);
        }
    }
}
