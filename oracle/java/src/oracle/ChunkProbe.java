package oracle;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.File;
import java.io.IOException;
import java.io.Writer;
import java.lang.reflect.Field;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.Random;
import java.util.TreeSet;

import net.minecraft.nbt.NbtByte;
import net.minecraft.nbt.NbtByteArray;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtInt;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtList;
import net.minecraft.server.world.ScheduledTick;
import net.minecraft.server.world.ServerWorld;
import net.minecraft.util.Logger;
import net.minecraft.world.World;
import net.minecraft.world.WorldData;
import net.minecraft.world.chunk.WorldChunk;
import net.minecraft.world.chunk.WorldChunkSection;
import net.minecraft.world.chunk.storage.AnvilChunkStorage;
import net.minecraft.world.gen.chunk.OverworldChunkGenerator;

/**
 * Golden data for chunk state and Anvil chunk NBT (suite chunknbt), using generated overworld chunks.
 *
 * chunkstate <seed> <type> <cx> <cz> <lowestHeight> heights <256 ints> sections <Y nonAir ticking>... sky <x: per
 *            section skylight bytes>...
 * chunknbt <seed> <type> <cx> <cz> <time> <populated> <inhabited> ticks <block x y z time priority>... nbt <x:>
 *          (NbtIo.write of {"Level": writeChunkToNbt(...)} - uncompressed; compression is verified separately)
 * chunkload <variant> <seed> <type> <cx> <cz> <time> in <x: input nbt> then one of:
 *          null | err:<Class>[/<Cause>] | ok <chunkX> <chunkZ> sections <Y nonAir ticking>... nbt <x: re-written>
 *          followed by: worldticks <block x y z time priority>... (the world's tick set after loading, TreeSet order)
 *          variant 21 runs with dimension.noSky = true.
 */
final class ChunkProbe {

    private final Writer out;

    ChunkProbe(Writer out) {
        this.out = out;
    }

    private void rec(String op, String... values) throws IOException {
        out.write(op);
        for (String v : values) {
            out.write(' ');
            out.write(v);
        }
        out.write('\n');
    }

    private static Field f(Class<?> c, String name) throws Exception {
        return Names.field(c, name);
    }

    private static World world(long seed, int type) throws Exception {
        World w = TerrainProbe.world(seed, TerrainProbe.TYPES[type]);
        f(ServerWorld.class, "scheduledTicks").set(w, new HashSet<ScheduledTick>());
        f(ServerWorld.class, "scheduledTicksInOrder").set(w, new TreeSet<ScheduledTick>());
        f(ServerWorld.class, "scheduledTicksThisTick").set(w, new ArrayList<ScheduledTick>());
        Logger quiet = (Logger) Proxy.newProxyInstance(Logger.class.getClassLoader(), new Class<?>[] {Logger.class},
                (proxy, m, args) -> null);
        f(World.class, "logger").set(w, quiet);
        return w;
    }

    private static void setTime(World w, long time) throws Exception {
        f(WorldData.class, "time").set(f(World.class, "data").get(w), time); // (World.data is protected)
    }

    @SuppressWarnings("unchecked")
    private static void clearTicks(World w) throws Exception {
        ((HashSet<ScheduledTick>) f(ServerWorld.class, "scheduledTicks").get(w)).clear();
        ((TreeSet<ScheduledTick>) f(ServerWorld.class, "scheduledTicksInOrder").get(w)).clear();
        ((ArrayList<ScheduledTick>) f(ServerWorld.class, "scheduledTicksThisTick").get(w)).clear();
    }

    private Method writeM;

    private byte[] write(WorldChunk c, World w) throws Exception {
        if (writeM == null) {
            writeM = Names.method(AnvilChunkStorage.class, "writeChunkToNbt", WorldChunk.class, World.class,
                    NbtCompound.class);
        }
        NbtCompound root = new NbtCompound();
        NbtCompound level = new NbtCompound();
        root.put("Level", level);
        writeM.invoke(new AnvilChunkStorage(new File("unused")), c, w, level);
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        NbtIo.write(root, new DataOutputStream(bos));
        return bos.toByteArray();
    }

    private static String sections(WorldChunk c) throws Exception {
        StringBuilder sb = new StringBuilder("sections");
        Field nonAir = f(WorldChunkSection.class, "nonAirBlockCount");
        Field ticking = f(WorldChunkSection.class, "randomTickingBlockCount");
        for (WorldChunkSection s : c.getSections()) {
            if (s == null) continue;
            sb.append(' ').append(Probe.i(s.getOffsetY() >> 4)).append(' ').append(Probe.i(nonAir.getInt(s)))
                    .append(' ').append(Probe.i(ticking.getInt(s)));
        }
        return sb.toString();
    }

    private static NbtCompound read(byte[] b) throws IOException {
        return NbtIo.read(new DataInputStream(new ByteArrayInputStream(b)));
    }

    private static NbtCompound section(NbtCompound root, int k) {
        return (NbtCompound) root.getCompound("Level").getList("Sections").get(k);
    }

    void chunkNbt() throws Exception {
        Random g = new Random(24L);
        AnvilChunkStorage storage = new AnvilChunkStorage(new File("unused"));
        for (int s = 0; s < 4; s++) {
            long seed = g.nextLong();
            int type = s % 2;
            World w = world(seed, type);
            OverworldChunkGenerator gen = new OverworldChunkGenerator(w, seed, false);
            for (int q = 0; q < 6; q++) {
                int range = q < 4 ? 50 : 1000000;
                int cx = g.nextInt(2 * range) - range, cz = g.nextInt(2 * range) - range;
                WorldChunk c = gen.getChunk(cx, cz);
                // state right after getChunk (sections, height map, initial sky light)
                StringBuilder heights = new StringBuilder("heights");
                for (int h : c.heightMap) heights.append(' ').append(Probe.i(h));
                StringBuilder sky = new StringBuilder("sky");
                for (WorldChunkSection sec : c.getSections()) {
                    if (sec != null) sky.append(' ').append(NbtProbe.x(sec.getSkyLightStorage().data));
                }
                rec("chunkstate", Probe.l(seed), Probe.i(type), Probe.i(cx), Probe.i(cz), Probe.i(c.lowestHeight),
                        heights.toString(), sections(c), sky.toString());

                // writeChunkToNbt, with world time, flags and (for some chunks) scheduled ticks
                long time = q == 0 ? 0L : g.nextInt(3) == 0 ? g.nextLong() : g.nextInt(1000000);
                setTime(w, time);
                c.terrainPopulated = g.nextBoolean();
                c.inhabitedTime = g.nextInt(4) == 0 ? g.nextLong() : g.nextInt(100000);
                StringBuilder ticks = new StringBuilder("ticks");
                if (q % 2 == 1) {
                    @SuppressWarnings("unchecked")
                    TreeSet<ScheduledTick> inOrder = (TreeSet<ScheduledTick>) f(ServerWorld.class, "scheduledTicksInOrder").get(w);
                    @SuppressWarnings("unchecked")
                    ArrayList<ScheduledTick> thisTick = (ArrayList<ScheduledTick>) f(ServerWorld.class, "scheduledTicksThisTick").get(w);
                    int n = 1 + g.nextInt(8);
                    for (int k = 0; k < n; k++) {
                        // positions around the chunk, some outside the 2-block margin
                        int x = cx * 16 + g.nextInt(24) - 4, z = cz * 16 + g.nextInt(24) - 4, y = g.nextInt(256);
                        ScheduledTick t = new ScheduledTick(x, y, z, g.nextInt(4) == 0 ? 0 : 1 + g.nextInt(170));
                        t.setTime(time + (g.nextInt(3) == 0 ? g.nextLong() : g.nextInt(200) - 20));
                        t.setPriority(g.nextInt(5) - 2);
                        if (g.nextInt(5) == 0) thisTick.add(t);
                        else inOrder.add(t);
                    }
                    // record the world's ticks in the order getScheduledTicks visits them (TreeSet, then this-tick list)
                    for (ScheduledTick t : inOrder) ticks.append(' ').append(tick(t));
                    ticks.append(" thistick");
                    for (ScheduledTick t : thisTick) ticks.append(' ').append(tick(t));
                }
                byte[] nbt = write(c, w);
                rec("chunknbt", Probe.l(seed), Probe.i(type), Probe.i(cx), Probe.i(cz), Probe.l(time),
                        Probe.z(c.terrainPopulated), Probe.l(c.inhabitedTime), ticks.toString(), "nbt", NbtProbe.x(nbt));
                clearTicks(w);

                // loading (createChunkFromNbt) of the written data and of damaged variants, then writing again
                if (q % 2 == 1) continue; // chunks with ticks: loading them feeds the world tick list (world slice)
                for (int v = 0; v < VARIANTS; v++) {
                    NbtCompound root = read(nbt);
                    if (!mutate(v, root, g, cx, cz)) continue;
                    ByteArrayOutputStream in = new ByteArrayOutputStream();
                    NbtIo.write(root, new DataOutputStream(in));
                    String result;
                    boolean noSky = v == 21;
                    ((net.minecraft.world.dimension.Dimension) f(World.class, "dimension").get(w)).noSky = noSky;
                    try {
                        // protected in the original (the 3-argument loadChunk calls it)
                        WorldChunk l = (WorldChunk) Names.method(AnvilChunkStorage.class, "loadChunk", World.class, int.class,
                                int.class, NbtCompound.class).invoke(storage, w, cx, cz, root);
                        if (l == null) {
                            result = "null";
                        } else {
                            result = "ok " + Probe.i(l.chunkX) + " " + Probe.i(l.chunkZ) + " " + sections(l) + " nbt "
                                    + NbtProbe.x(write(l, w));
                        }
                    } catch (Throwable e) {
                        Throwable t = e instanceof InvocationTargetException ? e.getCause() : e;
                        result = NbtProbe.err(t);
                    }
                    ((net.minecraft.world.dimension.Dimension) f(World.class, "dimension").get(w)).noSky = false;
                    @SuppressWarnings("unchecked")
                    TreeSet<ScheduledTick> loaded = (TreeSet<ScheduledTick>) f(ServerWorld.class, "scheduledTicksInOrder").get(w);
                    StringBuilder lt = new StringBuilder(" worldticks");
                    for (ScheduledTick t : loaded) lt.append(' ').append(tick(t));
                    result += lt;
                    clearTicks(w);
                    rec("chunkload", Probe.i(v), Probe.l(seed), Probe.i(type), Probe.i(cx), Probe.i(cz), Probe.l(time),
                            "in", NbtProbe.x(in.toByteArray()), "then", result);
                }
            }
        }
    }

    private static NbtCompound item(int slot, int id, int count, int damage, NbtCompound tag) {
        NbtCompound c = new NbtCompound();
        c.putByte("Slot", (byte) slot);
        c.putShort("id", (short) id);
        c.putByte("Count", (byte) count);
        c.putShort("Damage", (short) damage);
        if (tag != null) c.put("tag", tag);
        return c;
    }

    private static NbtCompound te(String id, int x, int y, int z) {
        NbtCompound c = new NbtCompound();
        c.putString("id", id);
        c.putInt("x", x);
        c.putInt("y", y);
        c.putInt("z", z);
        return c;
    }

    private static NbtList items(NbtCompound... stacks) {
        NbtList l = new NbtList("Items");
        for (NbtCompound s : stacks) l.addElement(s);
        return l;
    }

    /**
     * Variants 22-27: block entities in TileEntities, with the blocks that hold them put into one section. 22 a chest (items in
     * slots 0 and 26, slots 27 and -1 ignored, a tag, a custom name), a furnace (items, BurnTime, CookTime), a dispenser
     * (slot 8, 9 ignored) and a spawner (all fields); 23 a chest plus an entity on a stone block (not stored); 24 a chest
     * (an unknown id would log through MinecraftServer.getInstance(), null in the probe: not tested) and a spawner with only EntityId / Delay; 25 two furnaces at one position (the later wins; a chest would update its
     * neighbours when marked removed, which the probe's fake world cannot answer) and a chest; 26 a chest without Items, one with an unregistered item, a negative damage and a count of 200; 27 a moving block
     * with a Piston entity (and one on a stone block), after a chest.
     */
    private static boolean tileEntities(int v, NbtCompound root, Random g, int cx, int cz) {
        NbtList secs = root.getCompound("Level").getList("Sections");
        if (secs.size() == 0) return false;
        NbtCompound sec = section(root, g.nextInt(secs.size()));
        int sy = sec.getByte("Y");
        byte[] b = sec.getByteArray("Blocks");
        int[][] p = new int[4][3];
        for (int k = 0; k < 4; k++) {
            p[k][0] = g.nextInt(16);
            p[k][1] = g.nextInt(16);
            p[k][2] = g.nextInt(16);
        }
        int[] ids = {54, 61, 23, 52};
        if (v == 25) ids = new int[]{61, 61, 54, 1};
        if (v == 27) ids = new int[]{54, 36, 1, 1};
        if (v == 25) {
            p[1][0] = p[0][0];
            p[1][1] = p[0][1];
            p[1][2] = p[0][2];
        }
        for (int k = 0; k < 4; k++) b[p[k][1] << 8 | p[k][2] << 4 | p[k][0]] = (byte) ids[k];
        if (v == 25) b[p[0][1] << 8 | p[0][2] << 4 | p[0][0]] = 61;
        sec.putByteArray("Blocks", b);
        int[] x = new int[4], y = new int[4], z = new int[4];
        for (int k = 0; k < 4; k++) {
            x[k] = cx * 16 + p[k][0];
            y[k] = sy * 16 + p[k][1];
            z[k] = cz * 16 + p[k][2];
        }
        NbtList list = new NbtList("TileEntities");
        NbtCompound tag = new NbtCompound();
        NbtList ench = new NbtList("ench");
        NbtCompound e1 = new NbtCompound();
        e1.putShort("id", (short) 16);
        e1.putShort("lvl", (short) 3);
        ench.addElement(e1);
        tag.put("ench", ench);
        if (v == 22) {
            NbtCompound chest = te("Chest", x[0], y[0], z[0]);
            chest.put("Items", items(item(0, 4, 5, 0, null), item(26, 276, 1, 3, tag), item(27, 4, 1, 0, null), item(-1, 4, 1, 0, null)));
            chest.putString("CustomName", "Loot");
            list.addElement(chest);
            NbtCompound furnace = te("Furnace", x[1], y[1], z[1]);
            furnace.put("Items", items(item(0, 12, 8, 0, null), item(1, 263, 3, 0, null), item(2, 265, 2, 0, null), item(-1, 4, 1, 0, null)));
            furnace.putShort("BurnTime", (short) 100);
            furnace.putShort("CookTime", (short) 50);
            list.addElement(furnace);
            NbtCompound trap = te("Trap", x[2], y[2], z[2]);
            trap.put("Items", items(item(8, 262, 12, 0, null), item(9, 4, 1, 0, null)));
            list.addElement(trap);
            NbtCompound sp = te("MobSpawner", x[3], y[3], z[3]);
            sp.putString("EntityId", "Zombie");
            sp.putShort("Delay", (short) 77);
            sp.putShort("MinSpawnDelay", (short) 100);
            sp.putShort("MaxSpawnDelay", (short) 300);
            sp.putShort("SpawnCount", (short) 2);
            sp.putShort("MaxNearbyEntities", (short) 9);
            sp.putShort("RequiredPlayerRange", (short) 20);
            sp.putShort("SpawnRange", (short) 3);
            list.addElement(sp);
        } else if (v == 23) {
            NbtCompound chest = te("Chest", x[0], y[0], z[0]);
            chest.put("Items", items(item(3, 280, 9, 0, null)));
            list.addElement(chest);
            list.addElement(te("Chest", x[2], y[2], z[2])); // the block there is not a chest holder
            NbtCompound furnace = te("Furnace", x[1], y[1], z[1]);
            furnace.put("Items", items());
            list.addElement(furnace);
        } else if (v == 24) {
            NbtCompound chest = te("Chest", x[0], y[0], z[0]);
            chest.put("Items", items(item(5, 17, 64, 1, null)));
            list.addElement(chest);
            NbtCompound sp = te("MobSpawner", x[3], y[3], z[3]);
            sp.putString("EntityId", "Minecart");
            sp.putShort("Delay", (short) -5);
            list.addElement(sp);
        } else if (v == 25) {
            NbtCompound c1 = te("Furnace", x[0], y[0], z[0]);
            c1.put("Items", items(item(1, 4, 1, 0, null)));
            list.addElement(c1);
            NbtCompound c2 = te("Furnace", x[1], y[1], z[1]);
            c2.put("Items", items(item(2, 5, 2, 1, null)));
            c2.putShort("BurnTime", (short) 1600);
            list.addElement(c2);
            NbtCompound chest = te("Chest", x[2], y[2], z[2]);
            chest.put("Items", items(item(1, 263, 1, 0, null)));
            list.addElement(chest);
        } else if (v == 26) {
            list.addElement(te("Chest", x[0], y[0], z[0]));
            NbtCompound furnace = te("Furnace", x[1], y[1], z[1]);
            furnace.put("Items", items(item(0, 5000, 3, 0, null), item(1, 263, 200, -5, null)));
            list.addElement(furnace);
            NbtCompound trap = te("Trap", x[2], y[2], z[2]);
            trap.put("Items", items(item(0, 4, 1, 0, null), item(0, 5, 2, 0, null)));
            trap.putString("CustomName", "");
            list.addElement(trap);
        } else {
            NbtCompound chest = te("Chest", x[0], y[0], z[0]);
            chest.put("Items", items(item(4, 4, 7, 0, null)));
            list.addElement(chest);
            NbtCompound pis = te("Piston", x[1], y[1], z[1]);
            pis.putInt("blockId", 1);
            pis.putInt("blockData", 0);
            pis.putInt("facing", 3);
            pis.putFloat("progress", 0.5F);
            pis.putBoolean("extending", true);
            list.addElement(pis);
            NbtCompound pis2 = te("Piston", x[2], y[2], z[2]);
            pis2.putInt("blockId", 12);
            list.addElement(pis2);
        }
        root.getCompound("Level").put("TileEntities", list);
        return true;
    }

    /**
     * Variants 28-31: the other block entity kinds. 28 a sign (long lines, a surrogate pair at the cut), a note block with
     * notes 30 and -3, a skull (rotation 200) and a beacon; 29 a command block (no CustomName), a comparator, two enchanting
     * tables (name and empty name) and jukeboxes (RecordItem / only Record); 30 an ender chest, a daylight sensor, an end
     * portal, a dropper (empty custom name), a hopper and a brewing stand (slot 4 ignored); 31 a sign whose Text2 is an int
     * (a wrong tag type).
     */
    private static boolean tileEntities2(int v, NbtCompound root, Random g, int cx, int cz) {
        NbtList secs = root.getCompound("Level").getList("Sections");
        if (secs.size() == 0) return false;
        NbtCompound sec = section(root, g.nextInt(secs.size()));
        int sy = sec.getByte("Y");
        byte[] b = sec.getByteArray("Blocks");
        int[] ids;
        if (v == 28) ids = new int[]{63, 25, 25, 144, 138, 68};
        else if (v == 29) ids = new int[]{137, 149, 116, 116, 84, 84};
        else if (v == 30) ids = new int[]{130, 151, 119, 158, 154, 117};
        else ids = new int[]{63, 1, 1, 1, 1, 1};
        int n = ids.length;
        int[] x = new int[n], y = new int[n], z = new int[n];
        for (int k = 0; k < n; k++) {
            int lx = g.nextInt(16), ly = g.nextInt(16), lz = g.nextInt(16);
            b[ly << 8 | lz << 4 | lx] = (byte) ids[k];
            x[k] = cx * 16 + lx;
            y[k] = sy * 16 + ly;
            z[k] = cz * 16 + lz;
        }
        sec.putByteArray("Blocks", b);
        NbtList list = new NbtList("TileEntities");
        if (v == 28) {
            NbtCompound s = te("Sign", x[0], y[0], z[0]);
            s.putString("Text1", "Hello world, this is long");
            s.putString("Text2", "");
            s.putString("Text3", "0123456789abcde😀xyz");
            s.putString("Text4", "short");
            list.addElement(s);
            NbtCompound n1 = te("Music", x[1], y[1], z[1]);
            n1.putByte("note", (byte) 30);
            list.addElement(n1);
            NbtCompound n2 = te("Music", x[2], y[2], z[2]);
            n2.putByte("note", (byte) -3);
            list.addElement(n2);
            NbtCompound sk = te("Skull", x[3], y[3], z[3]);
            sk.putByte("SkullType", (byte) 3);
            sk.putByte("Rot", (byte) 200);
            sk.putString("ExtraType", "Notch");
            list.addElement(sk);
            NbtCompound bc = te("Beacon", x[4], y[4], z[4]);
            bc.putInt("Primary", 1);
            bc.putInt("Secondary", 8);
            bc.putInt("Levels", 4);
            list.addElement(bc);
            NbtCompound ws = te("Sign", x[5], y[5], z[5]);
            ws.putString("Text1", "wall");
            list.addElement(ws);
        } else if (v == 29) {
            NbtCompound c = te("Control", x[0], y[0], z[0]);
            c.putString("Command", "say hi");
            c.putInt("SuccessCount", 3);
            list.addElement(c);
            NbtCompound cp = te("Comparator", x[1], y[1], z[1]);
            cp.putInt("OutputSignal", 9);
            list.addElement(cp);
            NbtCompound e1 = te("EnchantTable", x[2], y[2], z[2]);
            e1.putString("CustomName", "Tbl");
            list.addElement(e1);
            NbtCompound e2 = te("EnchantTable", x[3], y[3], z[3]);
            e2.putString("CustomName", "");
            list.addElement(e2);
            NbtCompound j1 = te("RecordPlayer", x[4], y[4], z[4]);
            j1.put("RecordItem", item(0, 2257, 1, 0, null));
            j1.putInt("Record", 2257);
            list.addElement(j1);
            NbtCompound j2 = te("RecordPlayer", x[5], y[5], z[5]);
            j2.putInt("Record", 2258);
            list.addElement(j2);
        } else if (v == 30) {
            list.addElement(te("EnderChest", x[0], y[0], z[0]));
            list.addElement(te("DLDetector", x[1], y[1], z[1]));
            list.addElement(te("Airportal", x[2], y[2], z[2]));
            NbtCompound d = te("Dropper", x[3], y[3], z[3]);
            d.put("Items", items(item(2, 4, 3, 0, null), item(8, 5, 1, 2, null)));
            d.putString("CustomName", "");
            list.addElement(d);
            NbtCompound h = te("Hopper", x[4], y[4], z[4]);
            h.put("Items", items(item(0, 4, 1, 0, null), item(4, 264, 2, 0, null), item(5, 4, 1, 0, null)));
            h.putInt("TransferCooldown", 7);
            h.putString("CustomName", "Funnel");
            list.addElement(h);
            NbtCompound br = te("Cauldron", x[5], y[5], z[5]);
            br.putShort("BrewTime", (short) 400);
            br.put("Items", items(item(0, 373, 1, 0, null), item(3, 372, 1, 0, null), item(4, 4, 1, 0, null)));
            list.addElement(br);
        } else {
            NbtCompound s = te("Sign", x[0], y[0], z[0]);
            s.putString("Text1", "a");
            s.putInt("Text2", 5);
            list.addElement(s);
        }
        root.getCompound("Level").put("TileEntities", list);
        return true;
    }

    private static String tick(ScheduledTick t) {
        return Probe.i(t.block) + " " + Probe.i(t.x) + " " + Probe.i(t.y) + " " + Probe.i(t.z) + " " + Probe.l(t.time) + " "
                + Probe.i(t.priority);
    }

    static final int VARIANTS = 32;

    /** Applies damage variant v; returns false if it does not apply to this chunk. */
    private static boolean mutate(int v, NbtCompound root, Random g, int cx, int cz) {
        NbtCompound level = root.getCompound("Level");
        NbtList secs = level.getList("Sections");
        int n = secs.size();
        switch (v) {
            case 0: return true; // plain round trip
            case 1: { // unregistered and randomly ticking block ids in Blocks
                if (n == 0) return false;
                for (int k = 0; k < 40; k++) {
                    byte[] b = section(root, g.nextInt(n)).getByteArray("Blocks");
                    int[] ids = {174, 200, 255, 2, 18, 59, 8, 10, 52, 95};
                    b[g.nextInt(4096)] = (byte) ids[g.nextInt(ids.length)];
                }
                return true;
            }
            case 2: { // an Add array (ids above 255: all unregistered in 1.6.4)
                if (n == 0) return false;
                byte[] add = new byte[2048];
                for (int k = 0; k < 30; k++) add[g.nextInt(2048)] = (byte) g.nextInt(256);
                section(root, g.nextInt(n)).putByteArray("Add", add);
                return true;
            }
            case 3: level.remove("Biomes"); return true;
            case 4: level.putByteArray("Biomes", new byte[100]); return true;
            case 5: { // sections in reverse order
                NbtList r = new NbtList("Sections");
                for (int k = n - 1; k >= 0; k--) r.addElement(secs.get(k));
                level.put("Sections", r);
                return true;
            }
            case 6: { // duplicate Y: a later section wins
                if (n < 2) return false;
                section(root, n - 1).putByte("Y", (byte) (section(root, 0).getByte("Y")));
                return true;
            }
            case 7: if (n == 0) return false; section(root, 0).putByte("Y", (byte) 16); return true;
            case 8: if (n == 0) return false; section(root, 0).putByteArray("Blocks", new byte[100]); return true;
            case 9: if (n == 0) return false; section(root, 0).put("Y", new NbtInt("Y", 1)); return true;
            case 10: level.putInt("xPos", cx + 1); return true; // relocation (the fix writes to the wrong compound)
            case 11: root.remove("Level"); return true;
            case 12: level.remove("Sections"); return true;
            case 13: level.remove("HeightMap"); return true;
            case 14: if (n == 0) return false; section(root, 0).putByteArray("SkyLight", new byte[10]); return true;
            case 15: if (n == 0) return false; section(root, 0).remove("Blocks"); return true;
            case 16: if (n == 0) return false; section(root, 0).putByte("Y", (byte) -1); return true;
            case 17: if (n == 0) return false; section(root, 0).putByteArray("Add", new byte[101]); return true;
            case 18: if (n == 0) return false; section(root, 0).putByteArray("Data", new byte[100]); return true;
            case 19: case 20: { // TileTicks: valid entries (incl. block 0), and for 20 a broken third entry
                NbtList ticks = new NbtList("TileTicks");
                for (int k = 0; k < 3; k++) {
                    NbtCompound t = new NbtCompound();
                    t.putInt("i", k == 0 ? 0 : 1 + g.nextInt(170));
                    t.putInt("x", cx * 16 + k * 3);
                    t.putInt("y", 10 + k);
                    t.putInt("z", cz * 16 + k);
                    t.putInt("t", g.nextInt(100) - 10);
                    t.putInt("p", g.nextInt(3) - 1);
                    if (v == 20 && k == 2) t.putShort("y", (short) 5);
                    ticks.addElement(t);
                }
                level.put("TileTicks", ticks);
                return true;
            }
            case 21: return true; // loaded and re-written in a world without sky light (dimension.noSky)
            case 22: case 23: case 24: case 25: case 26: case 27: return tileEntities(v, root, g, cx, cz);
            case 28: case 29: case 30: case 31: return tileEntities2(v, root, g, cx, cz);
            default: throw new IllegalArgumentException();
        }
    }

    @SuppressWarnings("unused")
    private static final Class<?>[] KEEP = {NbtByte.class, NbtByteArray.class};
}
