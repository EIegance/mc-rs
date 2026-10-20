package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "np8push" (NP8, T10b): a piston moves entities that {@link ScenarioNp8world} leaves out. One cell each on a stone floor east of the player
 * (piston at ox facing east, a stone block at ox + 1 pushed to ox + 2, the entity in ox + 2 pushed on into ox + 3 by {@code
 * MovingBlockEntity.moveEntities}: {@code Entity.move(dx, dy, dz)}):
 * <ol>
 * <li>sand that falls (made 0.9 above the floor: its box reaches into the moving block's cell for the ticks it falls);</li>
 * <li>a firework rocket (at rest).</li>
 * </ol>
 * (An arrow or a snowball would fly into the moving block: {@code World.rayTrace} through it is not ported.)
 * Records: {@code n8ent i:tick i:kind d:x d:y d:z i:extra} (an entity of the kind {@code oent} knows, made before the tick), the stage's
 * {@code fill}, {@code put}, {@code putlate}. 80 ticks. The first player stands still (no second player).
 */
final class ScenarioNp8push extends StageBase {
    static final int CASES = 2, FIRST = 10, PERIOD = 30;

    boolean secondPlayer() {
        return false;
    }

    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    void late(Ctx c, int x, int y, int z, int id, int meta, int flags) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("putlate i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:" + flags);
    }

    int ox(int k) {
        return px + 3 + 8 * k;
    }

    int oz() {
        return pz + 6;
    }

    void ent(Ctx c, int kind, double x, double y, double z, int extra) {
        Entity e;
        switch (kind) {
            case 21: e = new net.minecraft.entity.FallingBlockEntity(c.world, x, y, z, extra); break;
            case 22: e = new net.minecraft.entity.FireworksEntity(c.world, x, y, z, new ItemStack(401, 1, 0)); break;
            default: throw new IllegalStateException();
        }
        // (the constructors throw a rocket in a random direction; the replay sets the entity at rest as `oent` does)
        e.velocityX = 0.0;
        e.velocityY = 0.0;
        e.velocityZ = 0.0;
        c.world.addEntity(e);
        c.lines.add("n8ent i:" + c.i + " i:" + kind + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " i:" + extra);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            // the air over the stage and the stone floor under it
            fill(c, px - 4, py, pz - 4, px + 8 * CASES + 8, py + 8, pz + 12, 0);
            fill(c, px - 4, py - 1, pz - 4, px + 8 * CASES + 8, py - 1, pz + 12, 1);
            for (int k = 0; k < CASES; k++) {
                int x = ox(k), z = oz();
                // the piston (facing east) and its stone; the redstone block comes later behind it
                put(c, x, py, z, 33, 5);
                put(c, x + 1, py, z, 1, 0);
            }
        }
        for (int k = 0; k < CASES; k++) {
            int b = FIRST + PERIOD * k;
            int x = ox(k), z = oz();
            if (c.i == b) {
                switch (k) {
                    case 0: ent(c, 21, x + 2.5, py + 0.9, z + 0.5, 12); break;
                    default: ent(c, 22, x + 2.5, py, z + 0.5, 0); break;
                }
                late(c, x - 1, py, z, 152, 0, 3);
            }
        }
    }
}
