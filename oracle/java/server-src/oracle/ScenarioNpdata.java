package oracle;

import java.util.ArrayList;
import java.util.List;

import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtList;
import net.minecraft.network.packet.CloseInventoryMenuPacket;
import net.minecraft.network.packet.CustomPayloadPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "npdata" (NP5, enchantment / potion / map data): the data paths that stopped the port, in one run. The overworld at
 * night, a cleared stone stage (air 8 high), {@code Item.random} (5105) pinned, a second player (joined at 40) watching.
 * <ul>
 * <li>4 - 58: nine filled maps in the hotbar whose {@code data/map_N.dat} the probe writes first (the original loads a map
 * when an item asks for it): sizes 64 x 64, 100 x 80, 128 x 64, 32 x 128 (copied into the middle of the 16384 colours), 200 x 128
 * (an ArrayIndexOutOfBoundsException at the first element: the map exists, empty), 64 x 64 with 100 colours (the exception at the
 * 101st), no width or height (empty), a width written as an int (the exception after the scale), and a plain 128 x 128 (scale
 * -3 is read as 0, 9 as 4). Recorded as {@code npmap i:tick i:id x:root} (the NBT {@code data/map_N.dat} holds, uncompressed).</li>
 * <li>60 - 150: the anvil three blocks ahead with potions that carry {@code CustomPotionEffects}: the first effect names the
 * potion (its damage value's effects are ignored), a splash one has the prefix, an empty list falls back to the damage value
 * name, a damage value 0 is a water bottle. Each is renamed to its own name ({@code getHoverName()}, read from the original:
 * no cost, no result) and then to another one.</li>
 * <li>150 - 200: a custom potion with several effects (speed, jump boost, resistance, health boost, absorption) is drunk.</li>
 * <li>205 - 345: the player drinks Strength (8201), hits a boat and a minecart (the attack damage is base 1 times 2.3, operation
 * 2), holds an iron sword, drinks Weakness (8200: operation 0, -0.5) and hits again.</li>
 * <li>350 - 470: custom splash potions thrown at a pig, a zombie, the player's own feet and ahead.</li>
 * <li>from 12: dispensers (pulsed by a redstone block) with a custom splash potion at a pig, a drinkable custom potion (dropped),
 * and two enchanted flint and steels (Unbreaking III, and I on a worn one that breaks) in front of air.</li>
 * </ul>
 * Records: the d164 runner's ({@code wfill}, {@code mobat}, {@code oent}, {@code give}, {@code givenbt}, {@code xplevels},
 * {@code health}), the dispenser scenario's ({@code dfill}, {@code dmeta}, {@code ditem}, {@code circpin}) and {@code npmap}.
 */
final class ScenarioNpdata extends Scenario {
    static final int H = 30;
    int px, py, pz;
    int menuId = 0;
    int pig = -1, zombie = -1;
    int pins = 0;
    /** Pulses: {tick, x, y, z, on (1) / off (0)}. */
    final List<int[]> pulses = new ArrayList<int[]>();
    /** {tick, op, args...}: 1 anvil open, 2 click (slot, button, mode), 3 close, 4 rename, 5 give nbt (slot, stack), 6 xp levels, 7 select. */
    final List<Object[]> script = new ArrayList<Object[]>();

    static String d(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    void add(int tick, int op, Object... a) {
        Object[] o = new Object[a.length + 2];
        o[0] = tick;
        o[1] = op;
        System.arraycopy(a, 0, o, 2, a.length);
        script.add(o);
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
        for (int k = 0; k < effects.length; k += 3) list.addElement(effect(effects[k], effects[k + 1], effects[k + 2], k == 0 && effects.length > 3));
        tag.put("CustomPotionEffects", list);
        s.setNbt(tag);
        return s;
    }

    void nbt(Ctx c, int slot, ItemStack s) throws Exception {
        c.p.inventory.items[slot] = s;
        NbtCompound t = new NbtCompound();
        s.writeNbt(t);
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(t, new java.io.DataOutputStream(bo));
        c.lines.add("givenbt i:" + c.i + " i:" + slot + " " + ServerProbe.hex(bo.toByteArray()));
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
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(root, new java.io.DataOutputStream(bo));
        c.lines.add("npmap i:" + c.i + " i:" + id + " " + ServerProbe.hex(bo.toByteArray()));
    }

    NbtCompound map(int scale, int dimension, int cx, int cz, Object width, Object height, byte[] colors) {
        NbtCompound m = new NbtCompound();
        m.putByte("dimension", (byte) dimension);
        m.putInt("xCenter", cx);
        m.putInt("zCenter", cz);
        m.putByte("scale", (byte) scale);
        if (width instanceof Short) m.putShort("width", (Short) width);
        else if (width instanceof Integer) m.putInt("width", (Integer) width);
        if (height instanceof Short) m.putShort("height", (Short) height);
        if (colors != null) m.putByteArray("colors", colors);
        return m;
    }

    static byte[] pattern(int n, int mul) {
        byte[] b = new byte[n];
        for (int k = 0; k < n; k++) b[k] = (byte) ((k * mul + 3) % 60);
        return b;
    }

    void maps(Ctx c) throws Exception {
        int cx = (px >> 4) << 4, cz = (pz >> 4) << 4;
        mapFile(c, 100, map(1, 0, cx, cz, (short) 64, (short) 64, pattern(64 * 64, 7)));
        mapFile(c, 101, map(0, 0, cx, cz, (short) 100, (short) 80, pattern(100 * 80, 5)));
        mapFile(c, 102, map(2, 0, cx, cz, (short) 128, (short) 64, pattern(128 * 64, 3)));
        mapFile(c, 103, map(3, 0, cx, cz, (short) 200, (short) 128, pattern(200 * 128, 11)));
        mapFile(c, 104, map(1, 0, cx, cz, (short) 64, (short) 64, pattern(100, 13)));
        mapFile(c, 105, map(9, 0, cx, cz, null, null, pattern(16384, 17)));
        mapFile(c, 106, map(-3, 0, cx, cz, (short) 128, (short) 128, pattern(16384, 19)));
        mapFile(c, 107, map(1, 0, cx, cz, (short) 32, (short) 128, pattern(32 * 128, 23)));
        mapFile(c, 108, map(4, 0, cx, cz, (Integer) 64, (short) 64, pattern(64 * 64, 29)));
        for (int k = 0; k < 9; k++) PotionUtil.give(c, k, 358, 1, 100 + k);
    }

    // ---- the anvil (as ScenarioAnvil) ----

    void open(Ctx c) throws Exception {
        ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(px, py, pz + 3, 1, held == null ? -1 : held.id, held == null ? 0 : held.size, held == null ? 0 : held.getMetadata(), 0.5F, 1.0F, 0.5F));
        menuId = menuId % 100 + 1;
    }

    void click(Ctx c, int slot, int button, int mode) throws Exception {
        ItemStack expect = null;
        if ((mode == 0 || mode == 1) && slot >= 0 && slot < c.p.menu.slots.size()) {
            ItemStack cur = ((net.minecraft.inventory.slot.InventorySlot) c.p.menu.slots.get(slot)).getItem();
            expect = cur == null ? null : cur.copy();
        }
        PlayerProbe.queue(c.conn, c.lines, c.i, ScenarioEnchant.clickPacket(menuId, slot, button, ++PlayerProbe.interaction, mode, expect));
    }

    /** The anvil sequence for the potion in hotbar slot {@code slot}: its own name, then {@code other}. */
    void anvil(int t, int slot) {
        add(t, 1);
        add(t + 4, 2, H + slot, 0, 1);
        add(t + 6, 8, slot);
        add(t + 8, 2, 2, 0, 1);
        add(t + 10, 4, "Probe Elixir");
        add(t + 12, 2, 2, 0, 1);
        add(t + 16, 3);
    }

    // ---- dispensers (as ScenarioDispense) ----

    void dfill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id, int meta, int flags) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("dfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:" + meta + " i:" + flags);
    }

    void stock(Ctx c, int x, int y, int z, int slot, ItemStack s) throws Exception {
        ((net.minecraft.block.entity.DispenserBlockEntity) c.world.getBlockEntity(x, y, z)).setItem(slot, s);
        NbtCompound t = new NbtCompound();
        s.writeNbt(t);
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(t, new java.io.DataOutputStream(bo));
        c.lines.add("ditem i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + slot + " " + ServerProbe.hex(bo.toByteArray()));
    }

    /** A dispenser at (x, py, z) facing south with {@code s} in slot 0, pulsed at the ticks; stone walls round the front cell. */
    void dispenser(Ctx c, int x, int z, ItemStack s, int... ticks) throws Exception {
        dfill(c, x, py, z, x, py, z, 23, 3, 2);
        stock(c, x, py, z, 0, s);
        ServerProbe.pinDispenser(c.world, c.lines, x, py, z, 5200 + pins++);
        for (int t : ticks) {
            pulses.add(new int[]{t, x, py + 1, z, 1});
            pulses.add(new int[]{t + 8, x, py + 1, z, 0});
        }
        dfill(c, x - 1, py, z + 1, x - 1, py, z + 2, 1, 0, 2);
        dfill(c, x + 1, py, z + 1, x + 1, py, z + 2, 1, 0, 2);
        dfill(c, x, py, z + 3, x, py, z + 3, 1, 0, 2);
    }

    ScenarioNpdata() {
        // the anvil: potion A (damage value 16 = an awkward potion, custom effects: speed II, then leaping), B (a splash potion
        // with damage value of Strength, custom: slowness first), C (an empty list), D (damage value 0)
        add(60, 6, 30);
        add(61, 5, 0, potion(16, 1, 1, 600, 8, 0, 300));
        add(61, 5, 1, potion(16384 | 8201, 2, 0, 800, 5, 0, 400));
        add(61, 5, 2, potion(8201));
        add(61, 5, 3, potion(0, 12, 0, 900));
        add(62, 7, 0);
        anvil(64, 0);
        add(84, 7, 1);
        anvil(86, 1);
        add(106, 7, 2);
        anvil(108, 2);
        add(128, 7, 3);
        anvil(130, 3);
    }

    void runScript(Ctx c) throws Exception {
        for (Object[] s : script) {
            if ((Integer) s[0] != c.i) continue;
            switch ((Integer) s[1]) {
                case 1: open(c); break;
                case 2: click(c, (Integer) s[2], (Integer) s[3], (Integer) s[4]); break;
                case 3: PlayerProbe.queue(c.conn, c.lines, c.i, new CloseInventoryMenuPacket(menuId)); break;
                case 4: PlayerProbe.queue(c.conn, c.lines, c.i, new CustomPayloadPacket("MC|ItemName", ((String) s[2]).getBytes())); break;
                case 5: nbt(c, (Integer) s[2], (ItemStack) s[3]); break;
                case 6:
                    c.p.addXp((Integer) s[2]);
                    c.lines.add("xplevels i:" + c.i + " i:" + s[2]);
                    break;
                case 7: selectSlot(c, (Integer) s[2]); break;
                case 8: {
                    // the stack in the hotbar slot named: its own hover name as the new name (the original's, whatever it is)
                    ItemStack st = ((net.minecraft.inventory.slot.InventorySlot) c.p.menu.slots.get(0)).getItem();
                    PlayerProbe.queue(c.conn, c.lines, c.i, new CustomPayloadPacket("MC|ItemName", st.getHoverName().getBytes()));
                    break;
                }
                default: throw new IllegalStateException();
            }
        }
    }

    Entity cartOrBoat(Ctx c, int kind, double x, double z) {
        Entity e = kind == 41 ? new net.minecraft.entity.vehicle.BoatEntity(c.world, x, py, z) : new net.minecraft.entity.vehicle.RideableMinecartEntity(c.world, x, py, z);
        c.world.addEntity(e);
        c.lines.add("oent i:" + c.i + " i:" + kind + " d:" + d(x) + " d:" + d(py) + " d:" + d(z) + " d:" + d(0.0) + " d:" + d(0.0) + " d:" + d(0.0) + " i:0");
        return e;
    }

    void hit(Ctx c, Entity e) throws Exception {
        if (e == null || e.removed) return;
        ScenarioThrow2.aimAt(c, e);
        interact(c, e.networkId, 1);
    }

    int boat = -1, cart = -1, boat2 = -1, cart2 = -1;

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
            // the anvil of the menu, three blocks ahead (facing 3 along z)
            PotionUtil.fill(c, px, py, pz + 3, px, py, pz + 3, 145, 3);
            // the dispensers, south of the player: a custom splash potion at a pig, a drinkable one, flint and steel over air and TNT
            ItemStack flint1 = new ItemStack(259, 1, 58);
            flint1.addEnchantment(net.minecraft.enchantment.Enchantment.UNBREAKING, 3);
            ItemStack flint2 = new ItemStack(259, 1, 64);
            flint2.addEnchantment(net.minecraft.enchantment.Enchantment.UNBREAKING, 1);
            dispenser(c, px + 6, pz + 8, potion(16384 | 8193, 2, 1, 900, 7, 0, 1), 20, 60);
            dispenser(c, px + 9, pz + 8, potion(8193, 1, 0, 600), 24);
            dispenser(c, px + 12, pz + 8, flint1, 100, 140, 180, 220, 260);
            dispenser(c, px + 15, pz + 8, flint2, 100, 140, 180);
            // the pig in front of the splash dispenser
            D157.place(c, 90, px + 6.5, py, pz + 10.5, 90.0F);
        }
        if (i >= 3) {
            for (int[] p : pulses) {
                if (p[0] == i) {
                    if (p[4] == 1) dfill(c, p[1], p[2], p[3], p[1], p[2], p[3], 152, 0, 3);
                    else dfill(c, p[1], p[2], p[3], p[1], p[2], p[3], 0, 0, 3);
                }
            }
        }
        if (i == 4) maps(c);
        if (i == 58) for (int k = 0; k < 9; k++) PotionUtil.clear(c, k);
        runScript(c);
        // the custom potion drunk
        if (i == 150) {
            nbt(c, 3, potion(16, 1, 2, 700, 8, 1, 400, 11, 0, 500, 21, 0, 600, 22, 1, 800));
            selectSlot(c, 3);
        }
        if (i == 152) PotionUtil.use(c, 373, 1, 16);
        // Strength drunk, a boat and a minecart hit
        if (i == 205) {
            PotionUtil.give(c, 4, 373, 1, 8201);
            PotionUtil.give(c, 5, 267, 1, 0);
            PotionUtil.give(c, 6, 373, 1, 8200);
            selectSlot(c, 4);
        }
        if (i == 207) PotionUtil.use(c, 373, 1, 8201);
        if (i == 236) {
            boat = cartOrBoat(c, 41, px + 2.5, pz - 2.5).networkId;
            cart = cartOrBoat(c, 42, px - 2.5, pz - 2.5).networkId;
        }
        if (i == 240 || i == 243) hit(c, entity(c, boat));
        if (i == 247 || i == 250) hit(c, entity(c, cart));
        if (i == 254) {
            boat2 = cartOrBoat(c, 41, px + 2.5, pz - 2.5).networkId;
            cart2 = cartOrBoat(c, 42, px - 2.5, pz - 2.5).networkId;
            selectSlot(c, 5);
        }
        if (i == 258 || i == 261) hit(c, entity(c, boat2));
        if (i == 264) selectSlot(c, 6);
        if (i == 266) PotionUtil.use(c, 373, 1, 8200);
        if (i == 300 || i == 303 || i == 306) {
            Entity e = entity(c, cart2);
            if (e != null && !e.removed) hit(c, e);
        }
        if (i == 310) selectSlot(c, 5);
        if (i == 314 || i == 317 || i == 320 || i == 323) {
            Entity e = entity(c, cart2);
            if (e != null && !e.removed) hit(c, e);
        }
        // custom splash potions thrown: at the pig, the zombie, the player's own feet, ahead
        if (i == 340) {
            zombie = D157.place(c, 54, px - 3.5, py, pz + 0.5, 270.0F).networkId;
            pig = D157.place(c, 90, px + 3.5, py, pz + 1.5, 90.0F).networkId;
            PotionUtil.setHealth(c, 20.0F);
        }
        ItemStack[] throwns = {
            potion(16384 | 8193, 1, 1, 1200, 2, 0, 900),
            potion(16384, 7, 0, 1, 6, 1, 1),
            potion(16384 | 16, 6, 1, 1, 19, 0, 300, 10, 1, 400),
            potion(16384 | 8201),
        };
        for (int k = 0; k < throwns.length; k++) {
            int g = 350 + 30 * k;
            if (i == g) {
                nbt(c, 7, throwns[k]);
                selectSlot(c, 7);
                switch (k) {
                    case 0: ScenarioThrow2.aimAt(c, entity(c, pig), 1.0); break;
                    case 1: ScenarioThrow2.aimAt(c, entity(c, zombie), 1.0); break;
                    case 2: ScenarioThrow2.look(c, 0.0F, 90.0F); break;
                    default: ScenarioThrow2.look(c, 90.0F, -5.0F); break;
                }
            }
            if (i == g + 4) PotionUtil.use(c, 373, 1, throwns[k].getMetadata());
        }
        if (i % 20 == 0 && i > 340 && c.p.invulnerableTimer < 18) PotionUtil.setHealth(c, 20.0F);
    }
}
