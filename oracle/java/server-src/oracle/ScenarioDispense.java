package oracle;

import java.util.ArrayList;
import java.util.List;

import net.minecraft.block.entity.DispenserBlockEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtList;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "dispense" (D165): every dispenser behaviour of 1.6.4. Two rows of 18 bays (a dispenser, a redstone block above
 * it that is put in and taken away to pulse it, and a target in the cell in front), four more dispensers around the
 * standing player (armour), all built at tick 2 on a cleared, floored arena. Row A (z + 4) faces south, row B (z - 4)
 * north: arrows, eggs, snowballs, experience bottles, splash and drinkable potions, spawn eggs (pig, sheep, cow, chicken,
 * horse), fire charges, fireworks (with and without a tag), a bucket cycled between a water source and the air, boats
 * (on water, over water, refused), buckets filled and emptied, minecarts (on a rail, over one, refused), flint and steel
 * (air, a fire, TNT), bone meal, dyes, TNT, plain items, an empty dispenser, dispensers facing up, down and west.
 *
 * <p>Records (the Rust test replays them in file order, per tick): {@code dfill i:tick x0 y0 z0 x1 y1 z1 id meta flags},
 * {@code dmeta i:tick x y z meta flags}, {@code ditem i:tick x y z slot <stack nbt hex>}, {@code circpin i:x i:y i:z l:seed}
 * (the dispenser's own Random, no tick), {@code horsehash i:networkId i:hash}.
 */
final class ScenarioDispense extends Scenario {
    int px, py, pz;
    /** Pulses: {tick, x, y, z, on (1) / off (0)}. */
    final List<int[]> pulses = new ArrayList<int[]>();
    int pins = 0;
    final java.util.Set<Integer> horsesSeen = new java.util.HashSet<Integer>();

    static int bayX(int px, int j) {
        return px - 25 + 3 * j;
    }

    void dfill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id, int meta, int flags) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("dfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:" + meta + " i:" + flags);
    }

    void put(Ctx c, int x, int y, int z, int id, int meta) {
        dfill(c, x, y, z, x, y, z, id, meta, 2);
    }

    void facing(Ctx c, int x, int y, int z, int meta) {
        c.world.setBlockMetadata(x, y, z, meta, 2);
        c.lines.add("dmeta i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + meta + " i:2");
    }

    void stock(Ctx c, int x, int y, int z, int slot, ItemStack s) throws Exception {
        ((DispenserBlockEntity) c.world.getBlockEntity(x, y, z)).setItem(slot, s);
        NbtCompound t = new NbtCompound();
        s.writeNbt(t);
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(t, new java.io.DataOutputStream(bo));
        c.lines.add("ditem i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + slot + " " + ServerProbe.hex(bo.toByteArray()));
    }

    void pin(Ctx c, int x, int y, int z) {
        ServerProbe.pinDispenser(c.world, c.lines, x, y, z, 7000 + pins++);
    }

    /** A dispenser at (x, py, z) facing {@code meta} with the stacks in slots 0.., pulsed at the ticks. */
    void dispenser(Ctx c, int x, int z, int meta, ItemStack[] items, int... ticks) throws Exception {
        put(c, x, py, z, 23, 3);
        facing(c, x, py, z, meta);
        for (int s = 0; s < items.length; s++) if (items[s] != null) stock(c, x, py, z, s, items[s]);
        pin(c, x, py, z);
        for (int t : ticks) {
            pulses.add(new int[]{t, x, py + 1, z, 1});
            pulses.add(new int[]{t + 8, x, py + 1, z, 0});
        }
    }

    static ItemStack[] one(ItemStack s) {
        return new ItemStack[]{s};
    }

    static ItemStack is(int id, int n, int meta) {
        return new ItemStack(id, n, meta);
    }

    /** Stone walls around the front cell F of a bay (left, right, far). */
    void walls(Ctx c, int x, int fz, int dir) {
        put(c, x - 1, py, fz, 1, 0);
        put(c, x + 1, py, fz, 1, 0);
        put(c, x, py, fz + dir, 1, 0);
    }

    static ItemStack fireworks(int flight) {
        ItemStack s = new ItemStack(401, 2, 0);
        NbtCompound tag = new NbtCompound();
        NbtCompound fw = new NbtCompound();
        fw.putByte("Flight", (byte) flight);
        NbtList ex = new NbtList();
        NbtCompound e = new NbtCompound();
        e.putByte("Type", (byte) 1);
        e.putIntArray("Colors", new int[]{0xFF0000, 0x00FF00});
        e.putBoolean("Flicker", true);
        ex.addElement(e);
        fw.put("Explosions", ex);
        tag.putCompound("Fireworks", fw);
        s.setNbt(tag);
        return s;
    }

    void build(Ctx c) throws Exception {
        px = MathHelper.floor(c.p.x);
        py = MathHelper.floor(c.p.y);
        pz = MathHelper.floor(c.p.z);
        int x0 = px - 28, x1 = px + 28;
        dfill(c, x0, py, pz - 14, x1, py + 5, pz + 14, 0, 0, 2);
        dfill(c, x0, py - 1, pz - 14, x1, py - 1, pz + 14, 1, 0, 2);
        int az = pz + 4, bz = pz - 4;
        // ---- row A (facing south, front cell at pz + 5)
        int fa = pz + 5;
        for (int j = 0; j < 18; j++) {
            int x = bayX(px, j);
            int t = 10 + 3 * j;
            switch (j) {
                case 0: dispenser(c, x, az, 3, one(is(262, 3, 0)), t, t + 40, t + 80); break;
                case 1: dispenser(c, x, az, 3, one(is(344, 2, 0)), t, t + 40); break;
                case 2: dispenser(c, x, az, 3, one(is(332, 3, 0)), t, t + 40, t + 80); break;
                case 3: dispenser(c, x, az, 3, one(is(384, 2, 0)), t, t + 40); break;
                case 4: dispenser(c, x, az, 3, one(is(373, 2, 16388)), t, t + 40); break;
                case 5: dispenser(c, x, az, 3, one(is(373, 2, 8197)), t, t + 40); break;
                case 6: dispenser(c, x, az, 3, one(is(383, 2, 90)), t, t + 40); break;
                case 7: dispenser(c, x, az, 3, one(is(383, 1, 91)), t); break;
                case 8: dispenser(c, x, az, 3, one(is(383, 1, 92)), t); break;
                case 9: dispenser(c, x, az, 3, one(is(383, 1, 93)), t); break;
                case 10: dispenser(c, x, az, 3, one(is(383, 1, 100)), t); break;
                case 11:
                    dispenser(c, x, az, 3, one(is(385, 2, 0)), t, t + 40);
                    dfill(c, x, py, pz + 12, x, py + 2, pz + 12, 1, 0, 2);
                    break;
                case 12: dispenser(c, x, az, 3, one(fireworks(1)), t, t + 40); break;
                case 13: dispenser(c, x, az, 3, one(is(401, 2, 0)), t, t + 40); break;
                case 14:
                    dispenser(c, x, az, 3, one(is(326, 1, 0)), t, t + 30, t + 60);
                    walls(c, x, fa, 1);
                    break;
                case 15: dispenser(c, x, az, 3, new ItemStack[0], t, t + 30); break;
                case 16: dispenser(c, x, az, 4, one(is(1, 3, 0)), t, t + 20, t + 40); break;
                case 17:
                    dispenser(c, x, az, 3, one(is(259, 1, 0)), 230);
                    put(c, x, py, fa, 46, 0);
                    break;
            }
        }
        // ---- row B (facing north, front cell at pz - 5)
        int fb = pz - 5;
        for (int j = 0; j < 18; j++) {
            int x = bayX(px, j);
            int t = 12 + 3 * j;
            switch (j) {
                case 0:
                    dispenser(c, x, bz, 2, one(is(333, 2, 0)), t, t + 40);
                    walls(c, x, fb, -1);
                    put(c, x, py, fb, 9, 0);
                    break;
                case 1:
                    dispenser(c, x, bz, 2, one(is(333, 1, 0)), t);
                    put(c, x, py - 1, fb, 9, 0);
                    break;
                case 2:
                    dispenser(c, x, bz, 2, one(is(333, 1, 0)), t);
                    put(c, x, py, fb, 1, 0);
                    break;
                case 3:
                    dispenser(c, x, bz, 2, one(is(327, 1, 0)), t, t + 40, t + 80);
                    walls(c, x, fb, -1);
                    break;
                case 4:
                    dispenser(c, x, bz, 2, one(is(326, 1, 0)), t);
                    put(c, x, py, fb, 1, 0);
                    break;
                case 5:
                    dispenser(c, x, bz, 2, one(is(325, 2, 0)), t, t + 30, t + 60, t + 90);
                    walls(c, x, fb, -1);
                    put(c, x, py, fb, 9, 0);
                    break;
                case 6:
                    dispenser(c, x, bz, 2, one(is(325, 1, 0)), t);
                    walls(c, x, fb, -1);
                    put(c, x, py, fb, 9, 3);
                    break;
                case 7:
                    dispenser(c, x, bz, 2, one(is(328, 2, 0)), t, t + 40);
                    put(c, x, py, fb, 66, 0);
                    break;
                case 8:
                    dispenser(c, x, bz, 2, one(is(328, 1, 0)), t);
                    put(c, x, py - 2, fb, 1, 0);
                    put(c, x, py - 1, fb, 66, 0);
                    break;
                case 9:
                    dispenser(c, x, bz, 2, one(is(342, 1, 0)), t);
                    put(c, x, py, fb, 66, 0);
                    break;
                case 10:
                    dispenser(c, x, bz, 2, one(is(328, 1, 0)), t);
                    put(c, x, py, fb, 1, 0);
                    break;
                case 11:
                    dispenser(c, x, bz, 2, one(is(259, 2, 0)), t, t + 40);
                    break;
                case 12:
                    dispenser(c, x, bz, 2, one(is(351, 3, 15)), t, t + 30, t + 60);
                    put(c, x, py - 1, fb, 60, 7);
                    put(c, x, py, fb, 59, 0);
                    break;
                case 13:
                    dispenser(c, x, bz, 2, one(is(351, 2, 15)), t, t + 30);
                    put(c, x, py, fb, 1, 0);
                    break;
                case 14: dispenser(c, x, bz, 2, one(is(351, 2, 1)), t, t + 30); break;
                case 15: dispenser(c, x, bz, 0, one(is(332, 2, 0)), t, t + 30); break;
                case 16: dispenser(c, x, bz, 1, one(is(262, 2, 0)), t, t + 30); break;
                case 17: dispenser(c, x, bz, 2, one(is(46, 1, 0)), 200); break;
            }
        }
        // ---- the armour dispensers around the player (their front cell is the player's)
        dispenser(c, px, pz - 1, 3, one(is(306, 2, 0)), 14, 60);
        dispenser(c, px, pz + 1, 2, one(is(307, 1, 0)), 18);
        dispenser(c, px - 1, pz, 5, one(is(308, 1, 0)), 22);
        dispenser(c, px + 1, pz, 4, one(is(309, 1, 0)), 70);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) build(c);
        if (c.i < 3) return;
        for (int[] p : pulses) {
            if (p[0] == c.i) {
                if (p[4] == 1) dfill(c, p[1], p[2], p[3], p[1], p[2], p[3], 152, 0, 3);
                else dfill(c, p[1], p[2], p[3], p[1], p[2], p[3], 0, 0, 3);
            }
        }
        recordHorses(c, horsesSeen);
    }

    /** The identity hash of a horse's jump strength attribute (the tracker's set order), recorded once the horse exists. */
    static void recordHorses(Ctx c, java.util.Set<Integer> seen) {
        for (Object o : c.world.entities) {
            if (o instanceof net.minecraft.entity.living.mob.passive.animal.HorseBaseEntity) {
                net.minecraft.entity.living.LivingEntity e = (net.minecraft.entity.living.LivingEntity) o;
                if (seen.add(e.networkId)) {
                    try {
                        java.lang.reflect.Field f = Names.field(net.minecraft.entity.living.mob.passive.animal.HorseBaseEntity.class, "JUMP_STRENGTH_ATTRIBUTE");
                        f.setAccessible(true);
                        Object attr = f.get(null);
                        c.lines.add("horsehash i:" + e.networkId + " i:" + System.identityHashCode(e.getAttribute((net.minecraft.entity.living.attribute.EntityAttribute) attr)));
                    } catch (ReflectiveOperationException ex) {
                        throw new RuntimeException(ex);
                    }
                }
            }
        }
    }
}
