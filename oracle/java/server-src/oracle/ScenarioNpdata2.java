package oracle;

import java.util.ArrayList;
import java.util.List;

import net.minecraft.entity.Entities;
import net.minecraft.entity.Entity;
import net.minecraft.entity.projectile.PotionEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtDouble;
import net.minecraft.nbt.NbtList;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "npdata2" (T10a, the survivors of the NP5 mutation run: what {@link ScenarioNpdata} does not tell apart). The overworld
 * at night, a cleared stone stage, {@code Item.random} (5105) pinned, a second player (joined at 40) watching.
 * <ul>
 * <li>4 - 58: two filled maps whose {@code data/map_N.dat} have an odd width: 65 x 64 and 127 x 33 (copied into the middle of the 16384
 * colours: the left margin is {@code (128 - width) / 2}, which an odd width rounds). Recorded as {@code npmap i:tick i:id x:root}.</li>
 * <li>20: a thrown potion made from save data ({@code Entities.create(nbt)}, as a chunk would make it) whose item stack has a
 * {@code CustomPotionEffects} tag, above a pig: it is read, written again ({@code exent i:tick i:add x:input x:saved-again}) and added;
 * the tag, not the damage value (splash regeneration), decides what the pig gets.</li>
 * <li>60 - 280: the player drinks custom potions with one effect each, water breathing (13) and saturation (23), then fire resistance,
 * invisibility and night vision together: the colour of the effects in the player's metadata is the average of the effects' own.</li>
 * <li>from 100: three dispensers hold flint and steel (Unbreaking III, new; Unbreaking I, worn; Unbreaking III, worn) in front of
 * air; the fire put by each pulse is taken away two ticks before the next, 20 pulses 12 ticks apart. A point of damage that Unbreaking
 * ignores leaves the stack as it is ({@code ItemStack.takeDamage} returns false, the stack stays), one that is not ignored counts.</li>
 * </ul>
 * Records: the d164 runner's ({@code wfill}, {@code mobat}, {@code give}, {@code givenbt}, {@code health}), the dispenser scenario's
 * ({@code dfill}, {@code ditem}, {@code circpin}), {@code npmap} and {@code exent}.
 */
final class ScenarioNpdata2 extends Scenario {
    int px, py, pz;
    int pins = 0;
    int idx = 0;
    /** Pulses: {tick, x, y, z, on (1) / off (0)}. */
    final List<int[]> pulses = new ArrayList<int[]>();
    /** Fire clears: {tick, x, y, z}. */
    final List<int[]> clears = new ArrayList<int[]>();

    static String d(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static NbtList dlist(double... v) {
        NbtList l = new NbtList();
        for (double x : v) l.addElement(new NbtDouble(null, x));
        return l;
    }

    // ---- stacks ----

    static NbtCompound effect(int id, int amplifier, int duration, boolean ambient) {
        NbtCompound e = new NbtCompound();
        e.putByte("Id", (byte) id);
        e.putByte("Amplifier", (byte) amplifier);
        e.putInt("Duration", duration);
        e.putBoolean("Ambient", ambient);
        return e;
    }

    /** A potion (damage value {@code meta}) with {@code CustomPotionEffects}; each effect is {id, amplifier, duration}. */
    static ItemStack potion(int meta, int... effects) {
        ItemStack s = new ItemStack(373, 1, meta);
        NbtCompound tag = new NbtCompound();
        NbtList list = new NbtList();
        for (int k = 0; k < effects.length; k += 3) list.addElement(effect(effects[k], effects[k + 1], effects[k + 2], false));
        tag.put("CustomPotionEffects", list);
        s.setNbt(tag);
        return s;
    }

    static byte[] bytes(NbtCompound n) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(n, new java.io.DataOutputStream(bo));
        return bo.toByteArray();
    }

    void nbt(Ctx c, int slot, ItemStack s) throws Exception {
        c.p.inventory.items[slot] = s;
        NbtCompound t = new NbtCompound();
        s.writeNbt(t);
        c.lines.add("givenbt i:" + c.i + " i:" + slot + " " + ServerProbe.hex(bytes(t)));
    }

    // ---- maps ----

    /** Writes {@code data/map_<id>.dat} (what {@code SavedDataStorage} reads) and records the uncompressed root. */
    void mapFile(Ctx c, int id, NbtCompound data) throws Exception {
        NbtCompound root = new NbtCompound();
        root.putCompound("data", data);
        java.io.File f = c.world.getStorage().getDataFile("map_" + id);
        f.getParentFile().mkdirs();
        java.io.FileOutputStream out = new java.io.FileOutputStream(f);
        net.minecraft.nbt.NbtIo.writeCompressed(root, out);
        out.close();
        c.lines.add("npmap i:" + c.i + " i:" + id + " " + ServerProbe.hex(bytes(root)));
    }

    NbtCompound map(int scale, int dimension, int cx, int cz, int width, int height, byte[] colors) {
        NbtCompound m = new NbtCompound();
        m.putByte("dimension", (byte) dimension);
        m.putInt("xCenter", cx);
        m.putInt("zCenter", cz);
        m.putByte("scale", (byte) scale);
        m.putShort("width", (short) width);
        m.putShort("height", (short) height);
        m.putByteArray("colors", colors);
        return m;
    }

    static byte[] pattern(int n, int mul) {
        byte[] b = new byte[n];
        for (int k = 0; k < n; k++) b[k] = (byte) ((k * mul + 3) % 60);
        return b;
    }

    // ---- dispensers (as ScenarioNpdata) ----

    void dfill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id, int meta, int flags) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("dfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:" + meta + " i:" + flags);
    }

    void stock(Ctx c, int x, int y, int z, int slot, ItemStack s) throws Exception {
        ((net.minecraft.block.entity.DispenserBlockEntity) c.world.getBlockEntity(x, y, z)).setItem(slot, s);
        NbtCompound t = new NbtCompound();
        s.writeNbt(t);
        c.lines.add("ditem i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + slot + " " + ServerProbe.hex(bytes(t)));
    }

    /** A dispenser at (x, py, z) facing south with {@code s} in slot 0, pulsed {@code count} times from {@code first}, {@code period} apart. */
    void dispenser(Ctx c, int x, int z, ItemStack s, int first, int period, int count) throws Exception {
        dfill(c, x, py, z, x, py, z, 23, 3, 2);
        stock(c, x, py, z, 0, s);
        ServerProbe.pinDispenser(c.world, c.lines, x, py, z, 5200 + pins++);
        for (int k = 0; k < count; k++) {
            int t = first + period * k;
            clears.add(new int[]{t - 2, x, py, z + 1});
            pulses.add(new int[]{t, x, py + 1, z, 1});
            pulses.add(new int[]{t + 4, x, py + 1, z, 0});
        }
        dfill(c, x - 1, py, z + 1, x - 1, py, z + 2, 1, 0, 2);
        dfill(c, x + 1, py, z + 1, x + 1, py, z + 2, 1, 0, 2);
        dfill(c, x, py, z + 3, x, py, z + 3, 1, 0, 2);
    }

    /** Makes an entity from (changed) save data, records it as {@code exent i:tick i:idx i:add x:input x:saved-again}, adds it. */
    int exent(Ctx c, NbtCompound nb) throws Exception {
        nb.putLong("UUIDMost", 0L);
        nb.putLong("UUIDLeast", 0L);
        byte[] in = bytes(nb);
        Entity e = Entities.create(nb, c.world);
        if (e == null) throw new IllegalStateException("no entity from " + nb);
        NbtCompound back = new NbtCompound();
        if (!e.writeNbt(back)) throw new IllegalStateException("not saved");
        back.putLong("UUIDMost", 0L);
        back.putLong("UUIDLeast", 0L);
        c.lines.add("exent i:" + c.i + " i:" + (idx++) + " i:1 " + ServerProbe.hex(in) + " " + ServerProbe.hex(bytes(back)));
        c.world.addEntity(e);
        return e.networkId;
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            PotionUtil.pinItemRandom(c, 5105);
            c.world.getData().setTimeOfDay(15000L);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 12, py, pz - 12, px + 30, py + 8, pz + 16, 0, 0);
            PotionUtil.fill(c, px - 12, py - 1, pz - 12, px + 30, py - 1, pz + 16, 1, 0);
            // the dispensers, south of the player, flint and steel over air
            ItemStack f1 = new ItemStack(259, 1, 0);
            f1.addEnchantment(net.minecraft.enchantment.Enchantment.UNBREAKING, 3);
            ItemStack f2 = new ItemStack(259, 1, 60);
            f2.addEnchantment(net.minecraft.enchantment.Enchantment.UNBREAKING, 1);
            ItemStack f3 = new ItemStack(259, 1, 63);
            f3.addEnchantment(net.minecraft.enchantment.Enchantment.UNBREAKING, 3);
            dispenser(c, px + 6, pz + 8, f1, 100, 12, 20);
            dispenser(c, px + 9, pz + 8, f2, 101, 12, 20);
            dispenser(c, px + 12, pz + 8, f3, 102, 12, 20);
            // the pig the thrown potion lands on
            D157.place(c, 90, px - 6.5, py, pz + 4.5, 90.0F);
        }
        if (i >= 3) {
            for (int[] p : clears) {
                if (p[0] == i) dfill(c, p[1], p[2], p[3], p[1], p[2], p[3], 0, 0, 3);
            }
            for (int[] p : pulses) {
                if (p[0] == i) {
                    if (p[4] == 1) dfill(c, p[1], p[2], p[3], p[1], p[2], p[3], 152, 0, 3);
                    else dfill(c, p[1], p[2], p[3], p[1], p[2], p[3], 0, 0, 3);
                }
            }
        }
        if (i == 4) {
            int cx = (px >> 4) << 4, cz = (pz >> 4) << 4;
            mapFile(c, 100, map(1, 0, cx, cz, 65, 64, pattern(65 * 64, 7)));
            mapFile(c, 101, map(0, 0, cx, cz, 127, 33, pattern(127 * 33, 5)));
            for (int k = 0; k < 2; k++) PotionUtil.give(c, k, 358, 1, 100 + k);
        }
        if (i == 58) for (int k = 0; k < 2; k++) PotionUtil.clear(c, k);
        if (i == 20) {
            // a splash regeneration potion whose tag has other effects (slowness II, jump boost), 3 blocks over the pig
            PotionEntity pe = new PotionEntity(c.world, px - 6.5, py + 3.0, pz + 4.5, potion(16384 | 8193, 2, 1, 800, 8, 0, 400));
            NbtCompound s = new NbtCompound();
            pe.writeNbt(s);
            s.put("Motion", dlist(0.0, 0.0, 0.0));
            exent(c, s);
        }
        // custom potions drunk, one at a time: give, select, use (32 ticks later the effects start, 40 ticks long)
        int[][] drinks = {{60, 13}, {140, 23}, {220, 12, 14, 16}};
        for (int[] dr : drinks) {
            int g = dr[0];
            if (i == g) {
                int[] fx = new int[(dr.length - 1) * 3];
                for (int k = 1; k < dr.length; k++) {
                    fx[3 * (k - 1)] = dr[k];
                    fx[3 * (k - 1) + 1] = 0;
                    fx[3 * (k - 1) + 2] = 40;
                }
                nbt(c, 3, potion(16, fx));
                selectSlot(c, 3);
            }
            if (i == g + 2) PotionUtil.use(c, 373, 1, 16);
        }
    }
}
