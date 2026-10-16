package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "torchburn" (P9): a lit redstone torch whose support is switched between a redstone block (powered) and stone
 * (not) every 8 ticks, the switches made with neighbour updates (flags 3). The torch goes out on each powered toggle and
 * relights on the next unpowered one; its eighth toggle in 60 ticks burns it out (RedstoneTorchBlock.tick: the sound
 * {@code random.fizz} at the block centre, then five smoke particles, which the server does not send: its
 * ServerWorldEventListener.addParticle is empty).
 *
 * <p>Tick 2: a stone floor (y = py - 1) over x = px - 2 .. px + 2, z = pz + 1 .. pz + 3 and a lit torch (metadata 5) at
 * (px + 1, py, pz + 2) on its support (px + 1, py - 1, pz + 2). Powered (a redstone block) at ticks 2 + 8k, unpowered
 * (stone) at ticks 6 + 8k, k = 0 .. 9. The burn-out is at tick 60.
 *
 * <p>Every block set is recorded as {@code putf i:tick i:x i:y i:z i:id i:meta i:flags} (applied by the Rust test at that
 * tick, before it, in order).
 */
final class ScenarioTorchburn extends Scenario {
    int px, py, pz;

    void putf(Ctx c, int x, int y, int z, int id, int meta, int flags) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("putf i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:" + flags);
    }

    boolean secondPlayer() {
        return false;
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            for (int x = px - 2; x <= px + 2; x++) {
                for (int z = pz + 1; z <= pz + 3; z++) {
                    putf(c, x, py - 1, z, 1, 0, 2);
                }
            }
            putf(c, px + 1, py, pz + 2, 76, 5, 2);
        }
        int k = c.i - 2;
        if (c.i >= 2 && c.i <= 74 && k % 8 == 0) putf(c, px + 1, py - 1, pz + 2, 152, 0, 3);
        k = c.i - 6;
        if (c.i >= 6 && c.i <= 78 && k % 8 == 0) putf(c, px + 1, py - 1, pz + 2, 1, 0, 3);
    }
}
