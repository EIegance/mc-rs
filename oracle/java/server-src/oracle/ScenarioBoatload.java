package oracle;

import net.minecraft.entity.Entities;
import net.minecraft.entity.Entity;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "boatload" (HAS-VEHICLES-LOAD): a boat and a minecart that come into the world the way a saved chunk's entities do
 * ({@code WorldChunk.addEntity} + {@code World.loadEntities}, never {@code World.addEntity}), made from their own NBT: the world has
 * had no vehicle added in this session. At 2 a stone floor and air east of the player; at 3 the boat (x + 4.0) and the cart (x + 4.0,
 * z + 3.0) are loaded ({@code vload i:tick i:kind d:x d:y d:z}, kind 0 boat / 1 cart); at 8 a pig (no AI start-up: placed as
 * {@code placeMobs} does) and an item entity are put four blocks above each ({@code vmob}, {@code vitem}): they fall onto the boat's
 * collision box (a plain mover is blocked by a boat's box, not by a minecart's) and move on from there. Recorded for 80 ticks.
 */
final class ScenarioBoatload extends Scenario {
    int px, py, pz;

    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    void load(Ctx c, int kind, double x, double y, double z) throws Exception {
        Entity e = kind == 0 ? new net.minecraft.entity.vehicle.BoatEntity(c.world, x, y, z) : new net.minecraft.entity.vehicle.RideableMinecartEntity(c.world, x, y, z);
        NbtCompound n = new NbtCompound();
        e.writeNbtIfNotMount(n);
        EntityNbtProbe.zeroUuids(n);
        Entity fresh = Entities.create(n, c.world);
        c.world.getChunkAt(MathHelper.floor(fresh.x / 16.0), MathHelper.floor(fresh.z / 16.0)).addEntity(fresh);
        c.world.loadEntities(java.util.Collections.singletonList(fresh));
        c.lines.add("vload i:" + c.i + " i:" + kind + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z));
    }

    void drop(Ctx c, double x, double y, double z) {
        net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) Entities.create(90, c.world);
        m.setPositionAndAngles(x, y, z, 90.0F, 0.0F);
        c.world.addEntity(m);
        c.lines.add("vmob i:" + c.i + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " f:" + Integer.toHexString(Float.floatToRawIntBits(90.0F)));
        double ix = x + 0.2;
        c.world.addEntity(new net.minecraft.entity.ItemEntity(c.world, ix, y, z, new net.minecraft.item.ItemStack(4, 1, 0)));
        c.lines.add("vitem i:" + c.i + " d:" + hex(ix) + " d:" + hex(y) + " d:" + hex(z) + " i:4 i:1 i:0");
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px + 1, py - 1, pz - 3, px + 8, py - 1, pz + 6, 1);
            fill(c, px + 1, py, pz - 3, px + 8, py + 8, pz + 6, 0);
        }
        if (c.i == 3) {
            load(c, 0, px + 4.0, py, pz + 0.5);
            load(c, 1, px + 4.0, py, pz + 3.5);
        }
        if (c.i == 8) {
            drop(c, px + 4.0, py + 4.0, pz + 0.5);
            drop(c, px + 4.0, py + 4.0, pz + 3.5);
        }
    }
}
