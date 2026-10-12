package oracle;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.io.Writer;
import java.lang.reflect.Array;
import java.lang.reflect.Field;
import java.lang.reflect.Modifier;
import java.lang.reflect.ParameterizedType;
import java.util.ArrayList;
import java.util.List;
import java.util.Random;

import net.minecraft.block.Block;
import net.minecraft.entity.data.SyncedData;
import net.minecraft.util.math.BlockPos;
import net.minecraft.item.Item;
import net.minecraft.item.ItemStack;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtIo;
import net.minecraft.network.packet.Packet;

/**
 * Golden data for the network packets (suite packets): every registered packet class is filled with random public field
 * values (by type), written, read back into a fresh instance (what a peer does), written again and dumped.
 *
 * pkt <id> <bytes> <out> <size> <dump>        bytes: write() of the filled packet (no id byte); out: write() of the
 *                                             packet read from those bytes; size: its getSize(); dump: the fields
 *                                             of the read packet, in declaration order ("name=value;" with the
 *                                             official names), hex for strings
 * pkterr <id> <bytes> <kind>                  the bytes could not be read (kind: the exception class, simple name)
 * pktcut <id> <bytes> <n> <kind>              the first n bytes of valid bytes: the read fails with kind
 * pktskip <id> <kind>                         the filled packet could not be written (a filler gap, not a finding)
 */
final class PacketProbe {

    private final Writer out;

    PacketProbe(Writer out) {
        this.out = out;
    }

    static String hex(byte[] b) {
        if (b.length == 0) return "-";
        StringBuilder sb = new StringBuilder(b.length * 2);
        for (byte x : b) sb.append(Character.forDigit(x >> 4 & 15, 16)).append(Character.forDigit(x & 15, 16));
        return sb.toString();
    }

    static final int[] ITEM_IDS = {1, 4, 5, 256, 261, 267, 276, 322, 346, 373, 383, 384, 2256};

    // ------------------------------------------------------------------ filling

    private Object fill(Class<?> t, java.lang.reflect.Type generic, Random r, String field) throws Exception {
        if (t == int.class) return pickInt(r);
        if (t == long.class) return r.nextBoolean() ? r.nextLong() : (long) pickInt(r);
        if (t == short.class) return (short) pickInt(r);
        if (t == byte.class) return (byte) pickInt(r);
        if (t == boolean.class) return r.nextBoolean();
        if (t == float.class) return pickFloat(r);
        if (t == double.class) return (double) pickFloat(r) * (r.nextBoolean() ? 1.0 : 1e5) + (r.nextBoolean() ? 0.0 : r.nextDouble());
        if (t == char.class) return (char) r.nextInt(65536);
        if (t == String.class) return pickString(r);
        if (t == ItemStack.class) return r.nextInt(4) == 0 ? null : pickItem(r);
        if (t == NbtCompound.class) return r.nextInt(3) == 0 ? null : pickNbt(r);
        if (t == SyncedData.class) return pickSynced(r);
        if (!t.isEnum() && !t.isArray() && !t.isPrimitive() && t != String.class) {
            List<Object> instances = new ArrayList<Object>();
            for (Field f : t.getDeclaredFields()) {
                if (Modifier.isStatic(f.getModifiers()) && f.getType() == t) {
                    f.setAccessible(true);
                    Object o = f.get(null);
                    if (o != null && !instances.contains(o)) instances.add(o);
                }
            }
            if (!instances.isEmpty() && t.getName().indexOf("Packet") < 0) return instances.get(r.nextInt(instances.size()));
        }
        if (t.isEnum()) {
            Object[] cs = t.getEnumConstants();
            return cs[r.nextInt(cs.length)];
        }
        if (t.isArray()) {
            int n = r.nextInt(7);
            if (t == byte[].class && r.nextInt(5) == 0) n = r.nextInt(300);
            Object a = Array.newInstance(t.getComponentType(), n);
            for (int i = 0; i < n; i++) Array.set(a, i, fill(t.getComponentType(), null, r, field));
            return a;
        }
        return null; // not filled (SecretKey, PublicKey, Logger, lists the packet creates itself)
    }

    static int pickInt(Random r) {
        int[] palette = {0, 1, -1, 2, 7, 15, 16, 31, 100, 127, 128, 200, 255, 256, 1000, 32767, 32768, 65535, 65536, Integer.MAX_VALUE, Integer.MIN_VALUE};
        return r.nextInt(3) == 0 ? r.nextInt() : r.nextInt(2) == 0 ? palette[r.nextInt(palette.length)] : r.nextInt(256) - 128;
    }

    static float pickFloat(Random r) {
        float[] palette = {0f, -0f, 1f, -1f, 0.5f, 3.14159f, 90f, 360f, -180f, 1e-30f, 1e30f, Float.NaN, Float.POSITIVE_INFINITY, 0.0625f};
        return r.nextInt(3) == 0 ? Float.intBitsToFloat(r.nextInt()) : palette[r.nextInt(palette.length)];
    }

    static String pickString(Random r) {
        int n = r.nextInt(7);
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < n; i++) {
            int k = r.nextInt(6);
            sb.append(k == 0 ? (char) r.nextInt(65536) : k == 1 ? (char) (0xD800 + r.nextInt(2048)) : (char) ('a' + r.nextInt(26)));
        }
        return sb.toString();
    }

    static ItemStack pickItem(Random r) {
        ItemStack s = new ItemStack(ITEM_IDS[r.nextInt(ITEM_IDS.length)], 1 + r.nextInt(64), r.nextInt(3) == 0 ? r.nextInt(300) : 0);
        if (r.nextInt(3) == 0) s.nbt = pickNbt(r);
        return s;
    }

    static NbtCompound pickNbt(Random r) {
        NbtCompound c = new NbtCompound("");
        int n = r.nextInt(4);
        for (int i = 0; i < n; i++) {
            String key = "k" + i;
            switch (r.nextInt(6)) {
                case 0: c.putByte(key, (byte) r.nextInt()); break;
                case 1: c.putShort(key, (short) r.nextInt()); break;
                case 2: c.putInt(key, r.nextInt()); break;
                case 3: c.putFloat(key, pickFloat(r)); break;
                case 4: c.putString(key, pickString(r)); break;
                default: c.putLong(key, r.nextLong());
            }
        }
        return c;
    }

    static SyncedData pickSynced(Random r) {
        SyncedData d = new SyncedData();
        int n = r.nextInt(6);
        boolean[] used = new boolean[32];
        for (int i = 0; i < n; i++) {
            int id = r.nextInt(32);
            if (used[id]) continue;
            used[id] = true;
            switch (r.nextInt(6)) {
                case 0: d.register(id, Byte.valueOf((byte) r.nextInt())); break;
                case 1: d.register(id, Short.valueOf((short) r.nextInt())); break;
                case 2: d.register(id, Integer.valueOf(r.nextInt())); break;
                case 3: d.register(id, Float.valueOf(pickFloat(r))); break;
                case 4: d.register(id, pickString(r)); break;
                default: d.register(id, pickItem(r));
            }
        }
        return d;
    }

    // ------------------------------------------------------------------ dumping

    private static List<Field> fields(Class<?> c) {
        List<Field> out = new ArrayList<Field>();
        if (c.getSuperclass() != null && c.getSuperclass() != Object.class && c.getSuperclass() != Packet.class) out.addAll(fields(c.getSuperclass()));
        for (Field f : c.getDeclaredFields()) {
            if (Modifier.isStatic(f.getModifiers())) continue;
            out.add(f);
        }
        return out;
    }

    static String dumpValue(Object v) throws Exception {
        if (v == null) return "null";
        if (v instanceof Boolean) return ((Boolean) v) ? "z1" : "z0";
        if (v instanceof Byte || v instanceof Short || v instanceof Integer || v instanceof Long) return v.toString();
        if (v instanceof Float) return String.format("f%08x", Float.floatToRawIntBits((Float) v));
        if (v instanceof Double) return String.format("d%016x", Double.doubleToRawLongBits((Double) v));
        if (v instanceof Character) return "c" + (int) (Character) v;
        if (v instanceof String) {
            StringBuilder sb = new StringBuilder("s");
            for (char ch : ((String) v).toCharArray()) sb.append(String.format("%04x", (int) ch));
            return sb.toString();
        }
        if (v instanceof ItemStack) {
            ItemStack s = (ItemStack) v;
            return "item(" + s.id + "," + s.size + "," + s.getMetadata() + "," + (s.nbt == null ? "-" : hex(NbtIo.write(s.nbt))) + ")";
        }
        if (v instanceof java.security.PublicKey) return "pk(" + hex(((java.security.PublicKey) v).getEncoded()) + ")";
        if (v instanceof NbtCompound) return "nbt(" + hex(NbtIo.write((NbtCompound) v)) + ")";
        if (v instanceof Enum) return ((Enum<?>) v).name();
        if (v.getClass().isArray()) {
            StringBuilder sb = new StringBuilder("[");
            int n = Array.getLength(v);
            for (int i = 0; i < n; i++) sb.append(i == 0 ? "" : ",").append(dumpValue(Array.get(v, i)));
            return sb.append("]").toString();
        }
        if (v instanceof SyncedData) {
            StringBuilder sb = new StringBuilder("synced[");
            List<SyncedData.Entry> es = ((SyncedData) v).getAll();
            if (es != null) for (SyncedData.Entry e : es) sb.append(e.getId()).append(":").append(dumpValue(e.getValue())).append(",");
            return sb.append("]").toString();
        }
        if (v instanceof List) {
            StringBuilder sb = new StringBuilder("list[");
            for (Object o : (List<?>) v) sb.append(dumpValue(o)).append(",");
            return sb.append("]").toString();
        }
        // any other object: its fields in declaration order
        StringBuilder sb = new StringBuilder("obj{");
        for (Field f : fields(v.getClass())) {
            f.setAccessible(true);
            sb.append(Names.fieldName(f)).append("=").append(dumpValue(f.get(v))).append(";");
        }
        return sb.append("}").toString();
    }

    static String dump(Packet p) throws Exception {
        StringBuilder sb = new StringBuilder();
        for (Field f : fields(p.getClass())) {
            f.setAccessible(true);
            sb.append(Names.fieldName(f)).append("=").append(dumpValue(f.get(p))).append(";");
        }
        return sb.toString();
    }

    // ------------------------------------------------------------------ the suite

    void packets() throws Exception {
        Names.init(Block.class);
        Names.init(Packet.class);
        Item.BY_ID.getClass();
        for (int id = 0; id < 256; id++) {
            Class<? extends Packet> type = Packet.ID_TO_TYPE.get(id);
            if (type == null) continue;
            for (int variant = 0; variant < 40; variant++) {
                Random r = new Random(id * 1000L + variant);
                Packet p;
                try {
                    p = type.newInstance();
                    for (Field f : fields(type)) {
                        if (f.getDeclaringClass() == Packet.class) continue;
                        f.setAccessible(true);
                        String name = Names.fieldName(f);
                        Object v = fill(f.getType(), f.getGenericType(), r, name);
                        if (v != null || !f.getType().isPrimitive()) {
                            if (v != null) f.set(p, v);
                        }
                    }
                    hooks(p, r);
                } catch (Throwable t) {
                    rec("pktskip i:" + id + " " + t.getClass().getSimpleName());
                    break;
                }
                byte[] bytes;
                try {
                    bytes = write(p);
                } catch (Throwable t) {
                    rec("pktskip i:" + id + " write:" + t.getClass().getSimpleName() + ":" + t.getMessage());
                    continue;
                }
                Packet q = type.newInstance();
                try {
                    q.read(new DataInputStream(new ByteArrayInputStream(bytes)));
                } catch (Throwable t) {
                    rec("pkterr i:" + id + " " + hex(bytes) + " " + t.getClass().getSimpleName());
                    continue;
                }
                String again;
                try {
                    again = hex(write(q));
                } catch (Throwable t) {
                    again = "!" + t.getClass().getSimpleName(); // a packet read from the wire that cannot be written back
                }
                String size;
                try {
                    size = "i:" + q.getSize();
                } catch (Throwable t) {
                    size = "!" + t.getClass().getSimpleName();
                }
                rec("pkt i:" + id + " " + hex(bytes) + " " + again + " " + size + " " + dump(q));
                // truncations of the valid bytes: the read must fail the same way
                if (bytes.length > 0 && variant < 8) {
                    int n = r.nextInt(bytes.length);
                    byte[] cut = java.util.Arrays.copyOf(bytes, n);
                    Packet c = type.newInstance();
                    try {
                        c.read(new DataInputStream(new ByteArrayInputStream(cut)));
                        String w;
                        try {
                            w = hex(write(c));
                        } catch (Throwable t) {
                            w = "!" + t.getClass().getSimpleName();
                        }
                        rec("pktcut i:" + id + " " + hex(cut) + " i:" + n + " ok " + w + " " + dump(c));
                    } catch (Throwable t) {
                        rec("pktcut i:" + id + " " + hex(cut) + " i:" + n + " " + t.getClass().getSimpleName());
                    }
                }
            }
        }
    }

    /** Packets whose fields must be consistent with each other to be writable. */
    private void hooks(Packet p, Random r) throws Exception {
        String n = Names.simpleName(p.getClass());
        if (n.equals("ExplosionPacket")) {
            double x = r.nextDouble() * 200 - 100, y = r.nextDouble() * 200, z = r.nextDouble() * 200 - 100;
            List<BlockPos> l = new ArrayList<BlockPos>();
            for (int i = r.nextInt(5); i > 0; i--) l.add(new BlockPos((int) x + r.nextInt(256) - 128, (int) y + r.nextInt(256) - 128, (int) z + r.nextInt(256) - 128));
            set(p, "x", x); set(p, "y", y); set(p, "z", z); set(p, "damagedBlocks", l);
        } else if (n.equals("KeyPacket")) {
            int bits = 512 + r.nextInt(600);
            java.math.BigInteger mod = new java.math.BigInteger(bits, r).setBit(bits - 1).setBit(0);
            java.math.BigInteger exp = r.nextBoolean() ? java.math.BigInteger.valueOf(65537) : java.math.BigInteger.valueOf(3 + 2 * r.nextInt(1000));
            set(p, "key", pickString(r));
            set(p, "publicKey", java.security.KeyFactory.getInstance("RSA").generatePublic(new java.security.spec.RSAPublicKeySpec(mod, exp)));
        } else if (n.equals("SignUpdatePacket")) {
            String[] lines = new String[4];
            for (int i = 0; i < 4; i++) lines[i] = pickString(r);
            set(p, "lines", lines);
        } else if (n.equals("WorldChunkPacket")) {
            int count = r.nextInt(4);
            int mask = 0;
            for (int i = 0; i < 16 && count > 0; i++) if (r.nextInt(8) == 0 && Integer.bitCount(mask) < 3) mask |= 1 << i;
            boolean full = r.nextBoolean();
            set(p, "sectionsWithData", mask);
            set(p, "full", full);
            byte[] raw = new byte[r.nextInt(3) == 0 ? r.nextInt(100) : 12288 * Integer.bitCount(mask) + (full ? 256 : 0)];
            for (int i = 0; i < raw.length; i++) raw[i] = (byte) (r.nextInt(5) == 0 ? r.nextInt() : i / 64);
            java.util.zip.Deflater df = new java.util.zip.Deflater(-1);
            df.setInput(raw);
            df.finish();
            byte[] comp = new byte[raw.length + 64];
            int cs = df.deflate(comp);
            df.end();
            set(p, "compressedData", comp);
            set(p, "compressedSize", cs);
        } else if (n.equals("WorldChunksPacket")) {
            int c = 1 + r.nextInt(2);
            int[] cx = new int[c], cz = new int[c], sec = new int[c], upper = new int[c];
            for (int i = 0; i < c; i++) {
                cx[i] = r.nextInt(100) - 50; cz[i] = r.nextInt(100) - 50;
                sec[i] = r.nextInt(8); upper[i] = r.nextInt(4);
            }
            byte[] raw = new byte[r.nextInt(2000)];
            for (int i = 0; i < raw.length; i++) raw[i] = (byte) (r.nextInt(5) == 0 ? r.nextInt() : i / 32);
            java.util.zip.Deflater df = new java.util.zip.Deflater(-1);
            df.setInput(raw);
            df.finish();
            byte[] comp = new byte[raw.length + 64];
            int cs = df.deflate(comp);
            df.end();
            set(p, "chunkX", cx); set(p, "chunkZ", cz); set(p, "sections", sec); set(p, "sectionsWithBlockIdsUpper", upper);
            set(p, "compressedData", comp); set(p, "size", cs);
        }
    }

    private static void set(Packet p, String named, Object v) throws Exception {
        Field f = Names.field(p.getClass(), named);
        f.setAccessible(true);
        f.set(p, v);
    }

    static byte[] write(Packet p) throws IOException {
        ByteArrayOutputStream bo = new ByteArrayOutputStream();
        p.write(new DataOutputStream(bo));
        return bo.toByteArray();
    }

    private void rec(String line) throws IOException {
        out.write(line);
        out.write('\n');
    }
}
