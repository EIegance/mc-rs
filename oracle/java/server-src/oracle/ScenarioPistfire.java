package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "pistfire" (the piston-moved entities' {@code Entity.move} tail): a piston moves entities that meet a cactus or fire on the way, or that
 * burn and are pushed from under a roof into the rain. One cell each on a stone floor east of the player (piston at ox facing east, a stone block at
 * ox + 1 pushed to ox + 2, the entity in ox + 2 pushed on into ox + 3 by {@code MovingBlockEntity.moveEntities}: {@code Entity.move(dx, dy, dz)}), as
 * {@link ScenarioNp8push}. Slots (ox = px + 3 + 8 * slot):
 * <ol start="0">
 * <li>falling sand into fire (netherrack and fire at ox + 3): {@code takeFireDamage}, the fire timer;</li>
 * <li>the rain slot, used four times (the lane is rebuilt after each): a roof over ox - 1 .. ox + 2 (not over ox + 3, where it rains), and under it,
 * on fire for 5 seconds, pushed into the rain: falling sand, an item, an experience orb, a primed TNT (fuse 400). The burning one is dry under the roof,
 * so its own move does not put it out; {@code Entity.move} of the push does (a fizz drawn from its own Random);</li>
 * <li>falling sand (in the air, {@code fallingTicks} 5 so that its first-tick check is over) into a cactus;</li>
 * <li>an arrow stuck in the floor into a cactus;</li>
 * <li>a firework rocket (at rest) into a cactus;</li>
 * <li>a primed TNT (at rest on the floor) into fire.</li>
 * </ol>
 * The rain starts at tick 3. Records: {@code pse i:tick i:kind d:x d:y d:z i:extra i:fire i:rest i:fallingTicks} (an entity of the kind {@code oent}
 * knows, made before the tick; fire: seconds it burns; rest 1: velocity zeroed after the constructor; fallingTicks: a falling block's counter; kind 402 a
 * primed TNT with the fuse {@code extra}), the stage's {@code fill}, {@code put}, {@code putlate}, and {@code wweather}. The first player stands still
 * (no second player).
 */
final class ScenarioPistfire extends StageBase {
    static final int SLOTS = 6, RAIN = 1, RAIN_FIRST = 150, RAIN_PERIOD = 32;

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

    int ox(int slot) {
        return px + 3 + 8 * slot;
    }

    int oz() {
        return pz + 6;
    }

    void weather(Ctx c, boolean on) {
        c.world.getData().setRaining(on);
        c.world.getData().setRainTime(100000);
        c.lines.add("wweather i:" + c.i + " i:" + (on ? 1 : 0) + " i:100000");
    }

    void ent(Ctx c, int kind, double x, double y, double z, int extra, int fire, int fallingTicks) {
        Entity e = Dimmake.make(c.world, kind == 402 ? 20 : kind, x, y, z, 0.0, 0.0, 0.0, extra);
        e.velocityX = 0.0;
        e.velocityY = 0.0;
        e.velocityZ = 0.0;
        if (kind == 402) ((net.minecraft.entity.PrimedTntEntity) e).fuseTimer = extra;
        if (fallingTicks > 0) ((net.minecraft.entity.FallingBlockEntity) e).fallingTicks = fallingTicks;
        if (fire > 0) e.setOnFireFor(fire);
        c.world.addEntity(e);
        c.lines.add("pse i:" + c.i + " i:" + kind + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " i:" + extra + " i:" + fire + " i:1 i:" + fallingTicks);
    }

    /** The piston and its stone of a slot, as they are before the push. */
    void lane(Ctx c, int slot, boolean first) {
        int x = ox(slot), z = oz();
        if (first) {
            put(c, x, py, z, 33, 5);
            put(c, x + 1, py, z, 1, 0);
        } else {
            for (int dx = -1; dx <= 4; dx++) late(c, x + dx, py, z, 0, 0, 2);
            late(c, x, py, z, 33, 5, 2);
            late(c, x + 1, py, z, 1, 0, 2);
        }
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 3) weather(c, true);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            // the air over the stage and the stone floor under it
            fill(c, px - 4, py, pz - 4, px + 8 * SLOTS + 8, py + 8, pz + 12, 0);
            fill(c, px - 4, py - 1, pz - 4, px + 8 * SLOTS + 8, py - 1, pz + 12, 1);
            for (int slot = 0; slot < SLOTS; slot++) {
                int x = ox(slot), z = oz();
                lane(c, slot, true);
                // fire over netherrack (slots 0 and 5), a cactus on sand (slots 2, 3, 4; the cactus comes a tick after the push began: the moving block
                // next to it would break it)
                if (slot == 0 || slot == 5) {
                    put(c, x + 3, py - 1, z, 87, 0);
                    put(c, x + 3, py, z, 51, 0);
                }
                if (slot >= 2 && slot <= 4) put(c, x + 3, py - 1, z, 12, 0);
            }
            // the roof of the rain slot: over the arrival cell and what is behind it, not over the cell east of it
            fill(c, ox(RAIN) - 1, py + 3, oz() - 1, ox(RAIN) + 2, py + 3, oz() + 1, 1);
        }
        int z = oz();
        // slot 0: sand into fire (the sand falls: the piston is powered at once)
        if (c.i == 40) {
            ent(c, 21, ox(0) + 2.5, py + 0.9, z + 0.5, 12, 0, 5);
            late(c, ox(0) - 1, py, z, 152, 0, 3);
        }
        // slot 2: sand into a cactus (the sand falls: the piston is powered at once)
        if (c.i == 64) {
            ent(c, 21, ox(2) + 2.5, py + 0.9, z + 0.5, 12, 0, 5);
            late(c, ox(2) - 1, py, z, 152, 0, 3);
        }
        if (c.i == 65) late(c, ox(2) + 3, py, z, 81, 0, 2);
        // slot 3: an arrow (stuck in the floor by now) into a cactus
        if (c.i == 88) ent(c, 10, ox(3) + 2.5, py + 0.3, z + 0.5, 0, 0, 0);
        if (c.i == 96) late(c, ox(3) - 1, py, z, 152, 0, 3);
        if (c.i == 97) late(c, ox(3) + 3, py, z, 81, 0, 2);
        // slot 4: a rocket into a cactus
        if (c.i == 112) ent(c, 22, ox(4) + 2.5, py, z + 0.5, 0, 0, 0);
        if (c.i == 113) late(c, ox(4) - 1, py, z, 152, 0, 3);
        if (c.i == 114) late(c, ox(4) + 3, py, z, 81, 0, 2);
        // slot 5: TNT into fire (the last slot: its blast, 80 ticks later, is far from the others)
        if (c.i == 136) ent(c, 20, ox(5) + 2.5, py + 0.5, z + 0.5, 0, 0, 0);
        if (c.i == 137) late(c, ox(5) - 1, py, z, 152, 0, 3);
        // the rain slot, four times: the lane is rebuilt 14 ticks after each push
        for (int j = 0; j < 4; j++) {
            int t = RAIN_FIRST + RAIN_PERIOD * j;
            double ex = ox(RAIN) + 2.5, ez = z + 0.5;
            if (c.i == t) {
                switch (j) {
                    case 0: ent(c, 21, ex, py + 0.9, ez, 12, 5, 5); break;
                    case 1: ent(c, 1, ex, py + 0.13, ez, 0, 5, 0); break;
                    case 2: ent(c, 2, ex, py + 0.26, ez, 5, 5, 0); break;
                    default: ent(c, 402, ex, py + 0.5, ez, 400, 5, 0); break;
                }
                if (j == 0) late(c, ox(RAIN) - 1, py, z, 152, 0, 3);
            }
            if (c.i == t + 1 && j > 0) late(c, ox(RAIN) - 1, py, z, 152, 0, 3);
            if (c.i == t + 14) lane(c, RAIN, false);
        }
    }
}
