package oracle;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.io.RandomAccessFile;
import java.io.Writer;
import java.util.ArrayList;
import java.util.List;
import java.util.Random;
import java.util.zip.DeflaterOutputStream;

import net.minecraft.nbt.NbtByte;
import net.minecraft.nbt.NbtByteArray;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtDouble;
import net.minecraft.nbt.NbtElement;
import net.minecraft.nbt.NbtFloat;
import net.minecraft.nbt.NbtInt;
import net.minecraft.nbt.NbtIntArray;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtList;
import net.minecraft.nbt.NbtLong;
import net.minecraft.nbt.NbtShort;
import net.minecraft.nbt.NbtString;
import net.minecraft.world.chunk.storage.RegionFile;

/**
 * Golden data for NBT, compression and region files (suites nbt, nbtorder, compress, region).
 * Byte arrays are written as x:<hex>; UTF-16 strings as u:<hex of code units, 4 digits each>.
 * Failures are recorded as the Java exception class (and for CrashException its cause): err:<Class>[/<Cause>].
 */
final class NbtProbe {

    private final Writer out;
    private final Random g;

    NbtProbe(Writer out, long seed) {
        this.out = out;
        this.g = new Random(seed);
    }

    private void rec(String op, String... values) throws IOException {
        out.write(op);
        for (String v : values) {
            out.write(' ');
            out.write(v);
        }
        out.write('\n');
    }

    static String x(byte[] b) {
        StringBuilder sb = new StringBuilder("x:");
        for (byte v : b) sb.append(String.format("%02x", v & 0xff));
        return sb.toString();
    }

    static String u(String s) {
        StringBuilder sb = new StringBuilder("u:");
        for (int k = 0; k < s.length(); k++) sb.append(String.format("%04x", (int) s.charAt(k)));
        return sb.toString();
    }

    static String err(Throwable t) {
        String s = "err:" + Names.simpleName(t.getClass());
        if (Names.simpleName(t.getClass()).equals("CrashException") && t.getCause() != null) {
            s += "/" + Names.simpleName(t.getCause().getClass());
        }
        return s;
    }

    // ------------------------------------------------------------------ random data

    static final String[] KEYS = {"", "a", "b", "id", "Pos", "Motion", "Health", "Items", "Count", "Damage", "tag",
            "Level", "Sections", "Blocks", "Data", "x", "y", "z", "Name", "été", "中文",
            "😀", "\uD800", "\uDC00x", "nul\u0000nul", "Aa", "BB", "AaAa", "BBBB", "AaBB", "BBAa"};

    private String key() {
        if (g.nextInt(10) == 0) {
            StringBuilder sb = new StringBuilder();
            int n = g.nextInt(40);
            for (int k = 0; k < n; k++) sb.append((char) (g.nextInt(4) == 0 ? g.nextInt(0x10000) : 'a' + g.nextInt(26)));
            return sb.toString();
        }
        return KEYS[g.nextInt(KEYS.length)];
    }

    private NbtElement tag(String name, int depth) {
        int type = 1 + g.nextInt(depth < 4 ? 11 : 8);
        if (depth >= 4 && type >= 9) type = 11;
        switch (type) {
            case 1: return new NbtByte(name, (byte) g.nextInt());
            case 2: return new NbtShort(name, (short) g.nextInt());
            case 3: return new NbtInt(name, g.nextInt());
            case 4: return new NbtLong(name, g.nextLong());
            case 5: return new NbtFloat(name, g.nextInt(4) == 0 ? Float.intBitsToFloat(0x7f800001 + g.nextInt(1000))
                    : Float.intBitsToFloat(g.nextInt()));
            case 6: return new NbtDouble(name, Double.longBitsToDouble(g.nextLong()));
            case 7: {
                byte[] b = new byte[g.nextInt(40)];
                g.nextBytes(b);
                return new NbtByteArray(name, b);
            }
            case 8: return new NbtString(name, key());
            case 9: {
                NbtList l = new NbtList(name);
                int n = g.nextInt(6);
                int et = 1 + g.nextInt(depth < 3 ? 11 : 8);
                for (int k = 0; k < n; k++) {
                    // Homogeneous only: mixed lists misparse on read-back and can produce heap-dependent
                    // OutOfMemoryErrors (one small deterministic mixed case is in crafted()).
                    NbtElement e = typed(et, depth + 1);
                    l.addElement(e);
                }
                return l;
            }
            case 10: return compound(name, depth + 1);
            default: {
                int[] v = new int[g.nextInt(10)];
                for (int k = 0; k < v.length; k++) v[k] = g.nextInt();
                return new NbtIntArray(name, v);
            }
        }
    }

    private NbtElement typed(int type, int depth) {
        NbtElement t;
        do {
            t = tag("", depth);
        } while (t.getType() != type && !(type >= 9 && depth >= 4));
        return t;
    }

    private NbtCompound compound(String name, int depth) {
        NbtCompound c = new NbtCompound(name);
        int ops = g.nextInt(depth == 0 ? 25 : 10);
        for (int k = 0; k < ops; k++) {
            String key = key();
            if (g.nextInt(6) == 0) c.remove(key);
            else c.put(key, tag(key, depth));
        }
        return c;
    }

    static byte[] write(NbtCompound c) throws IOException {
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        NbtIo.write(c, new DataOutputStream(bos));
        return bos.toByteArray();
    }

    private void roundTrip(String op, byte[] in) throws IOException {
        String result;
        try {
            NbtCompound c = NbtIo.read(new DataInputStream(new ByteArrayInputStream(in)));
            try {
                result = x(write(c));
            } catch (Throwable t) {
                result = "w" + err(t);
            }
        } catch (Throwable t) {
            result = err(t);
        }
        rec(op, x(in), result);
    }

    // ------------------------------------------------------------------ suites

    /** Round trips (read -> write) of random trees and crafted inputs. */
    void nbt() throws IOException {
        for (int k = 0; k < 600; k++) {
            NbtCompound c = compound(k % 3 == 0 ? "" : key(), 0);
            byte[] b;
            try {
                b = write(c);
            } catch (IOException e) {
                continue; // e.g. string too long; covered by crafted cases
            }
            roundTrip("rt", b);
            // A copy() is serialized after re-insertion into a fresh HashMap: order may differ.
            rec("copy", x(b), x(write((NbtCompound) c.copy())));
        }
        for (byte[] b : crafted()) roundTrip("rt", b);
    }

    private static final class Bytes {
        final ByteArrayOutputStream bos = new ByteArrayOutputStream();
        final DataOutputStream d = new DataOutputStream(bos);

        Bytes b(int v) throws IOException { d.writeByte(v); return this; }
        Bytes s(int v) throws IOException { d.writeShort(v); return this; }
        Bytes i(int v) throws IOException { d.writeInt(v); return this; }
        Bytes l(long v) throws IOException { d.writeLong(v); return this; }
        Bytes utf(String v) throws IOException { d.writeUTF(v); return this; }
        Bytes raw(int... v) throws IOException { for (int x : v) d.writeByte(x); return this; }
        byte[] get() { return bos.toByteArray(); }
    }

    private List<byte[]> crafted() throws IOException {
        List<byte[]> l = new ArrayList<byte[]>();
        l.add(new byte[0]);                                                      // EOF at root
        l.add(new Bytes().b(0).get());                                           // root END
        l.add(new Bytes().b(1).utf("r").b(5).get());                             // root not a compound
        l.add(new Bytes().b(10).utf("").b(0).get());                             // empty compound
        l.add(new Bytes().b(10).utf("root").b(0).raw(1, 2, 3).get());            // trailing bytes ignored
        l.add(new Bytes().b(10).utf("").b(1).utf("k").b(1).b(1).utf("k").b(2).b(0).get()); // duplicate key
        l.add(new Bytes().b(10).utf("").b(1).utf("a").b(1).b(3).utf("b").i(2).b(1).utf("a").b(9).b(0).get());
        l.add(new Bytes().b(10).utf("").b(9).utf("L").b(10).i(0).b(0).get());    // empty list of compounds -> type 1
        l.add(new Bytes().b(10).utf("").b(9).utf("L").b(0).i(3).b(0).get());     // list of END x3
        l.add(new Bytes().b(10).utf("").b(9).utf("L").b(12).i(1).b(0).get());    // unknown list type
        l.add(new Bytes().b(10).utf("").b(9).utf("L").b(12).i(0).b(0).get());    // unknown type, empty
        l.add(new Bytes().b(10).utf("").b(9).utf("L").b(3).i(-1).b(0).get());    // negative list length
        l.add(new Bytes().b(10).utf("").b(12).utf("bad").b(0).get());            // unknown tag type
        l.add(new Bytes().b(10).utf("").b(7).utf("A").i(-5).b(0).get());         // negative byte[] length
        l.add(new Bytes().b(10).utf("").b(11).utf("A").i(-1).b(0).get());        // negative int[] length
        l.add(new Bytes().b(10).utf("").b(7).utf("A").i(100).raw(1, 2).get());   // truncated byte[]
        l.add(new Bytes().b(10).utf("").b(3).utf("i").raw(0, 0).get());          // truncated int
        l.add(new Bytes().b(10).utf("").b(1).utf("k").get());                    // truncated (no value)
        l.add(new Bytes().b(10).utf("").get());                                  // missing END
        l.add(new Bytes().b(10).s(5).raw('a', 'b').get());                       // truncated name
        // NaN payloads: written back canonical by floatToIntBits / doubleToLongBits
        l.add(new Bytes().b(10).utf("").b(5).utf("f").i(0x7f800001).b(5).utf("g").i(0xffc00123).b(6).utf("d")
                .l(0x7ff0000000000001L).b(6).utf("e").l(0xfff8000000000abcL).b(0).get());
        // Modified UTF-8: NUL as C0 80, supplementary as surrogate pairs, malformed sequences
        l.add(new Bytes().b(10).utf("").b(8).utf("s").raw(0, 4, 0xc0, 0x80, 'a', 'b').b(0).get());
        l.add(new Bytes().b(10).utf("").b(8).utf("s").raw(0, 1, 0x80).b(0).get());           // lone continuation
        l.add(new Bytes().b(10).utf("").b(8).utf("s").raw(0, 2, 0xe0, 0x80).b(0).get());     // truncated 3-byte
        l.add(new Bytes().b(10).utf("").b(8).utf("s").raw(0, 1, 0xf0).b(0).get());           // 4-byte lead
        l.add(new Bytes().b(10).utf("").b(8).utf("s").raw(0, 2, 0xc1, 0xbf).b(0).get());     // overlong (accepted by Java)
        l.add(new Bytes().b(10).utf("").b(8).utf("s").raw(0, 3, 0xed, 0xa0, 0x80).b(0).get()); // lone surrogate
        l.add(new Bytes().b(10).utf("").b(8).utf("s").raw(0, 2, 0xc2, 0x41).b(0).get());     // bad continuation
        // depth limits: compounds nested 511/512/513 deep, lists likewise
        for (int depth : new int[] {510, 511, 512, 513, 514}) {
            Bytes b = new Bytes().b(10).utf("");
            for (int k = 0; k < depth; k++) b.b(10).utf("c");
            for (int k = 0; k <= depth; k++) b.b(0);
            l.add(b.get());
            Bytes lb = new Bytes().b(10).utf("").b(9).utf("L");
            for (int k = 0; k < depth; k++) lb.b(9).i(1);
            lb.b(1).i(0).b(0);
            l.add(lb.get());
        }
        // Array lengths whose OutOfMemoryError does not depend on the heap ("Requested array size exceeds VM limit").
        l.add(new Bytes().b(10).utf("").b(7).utf("A").i(Integer.MAX_VALUE).b(0).get());
        l.add(new Bytes().b(10).utf("").b(7).utf("A").i(Integer.MAX_VALUE - 1).b(0).get());
        l.add(new Bytes().b(10).utf("").b(11).utf("A").i(Integer.MAX_VALUE).b(0).get());
        l.add(new Bytes().b(10).utf("").b(11).utf("A").i(Integer.MAX_VALUE - 1).b(0).get());
        // mixed-type list written by the API: element payloads written under the first element's type
        NbtCompound mixed = new NbtCompound("");
        NbtList ml = new NbtList();
        ml.addElement(new NbtInt("", 7));
        ml.addElement(new NbtString("", "hi"));
        ml.addElement(new NbtByte("", (byte) 1));
        mixed.put("m", ml);
        l.add(write(mixed));
        return l;
    }

    /** Flat put/remove sequences on one compound; records the resulting key iteration order. */
    void nbtOrder() throws IOException {
        for (int k = 0; k < 400; k++) {
            NbtCompound c = new NbtCompound("");
            StringBuilder ops = new StringBuilder();
            int n = k < 50 ? g.nextInt(10) : g.nextInt(k < 350 ? 200 : 2000);
            boolean collide = k % 7 == 0;
            for (int j = 0; j < n; j++) {
                String key = collide ? collidingKey() : (g.nextInt(3) == 0 ? KEYS[g.nextInt(KEYS.length)] : "k" + g.nextInt(n + 1));
                if (g.nextInt(5) == 0) {
                    c.remove(key);
                    ops.append(" r ").append(u(key));
                } else {
                    c.putInt(key, j);
                    ops.append(" p ").append(u(key));
                }
            }
            StringBuilder keys = new StringBuilder();
            for (NbtElement e : c.getValues()) keys.append(' ').append(u(e.getName()));
            rec("order", "ops" + ops, "keys" + keys);
        }
        // Copies: re-insertion into a fresh map
        for (int k = 0; k < 50; k++) {
            NbtCompound c = new NbtCompound("");
            StringBuilder ops = new StringBuilder();
            int n = g.nextInt(300);
            for (int j = 0; j < n; j++) {
                String key = "k" + g.nextInt(400);
                if (g.nextInt(3) == 0) { c.remove(key); ops.append(" r ").append(u(key)); }
                else { c.putInt(key, j); ops.append(" p ").append(u(key)); }
            }
            StringBuilder keys = new StringBuilder();
            for (NbtElement e : ((NbtCompound) c.copy()).getValues()) keys.append(' ').append(u(e.getName()));
            rec("copyorder", "ops" + ops, "keys" + keys);
        }
        // Tree bins that get split by a resize: keys sharing a bucket at capacity 64 ((h & 63) == 5) but differing
        // in bit 64, so growing to 128 splits the tree into lo/hi halves (re-treeify or untreeify each).
        List<String> pool = new ArrayList<String>();
        for (int j = 0; pool.size() < 400; j++) {
            String key = "s" + j;
            int h = key.hashCode();
            h ^= (h >>> 16);
            if ((h & 63) == 5) pool.add(key);
        }
        for (int k = 0; k < 40; k++) {
            NbtCompound c = new NbtCompound("");
            StringBuilder ops = new StringBuilder();
            int filler = 0;
            int steps = 60 + g.nextInt(300);
            for (int j = 0; j < steps; j++) {
                String key;
                int roll = g.nextInt(10);
                if (roll < 4) key = pool.get(g.nextInt(k < 20 ? 40 : pool.size()));
                else key = "fill" + (filler++);
                if (roll == 9 && j > 20) {
                    key = pool.get(g.nextInt(40));
                    c.remove(key);
                    ops.append(" r ").append(u(key));
                } else {
                    c.putInt(key, j);
                    ops.append(" p ").append(u(key));
                }
            }
            StringBuilder keys = new StringBuilder();
            for (NbtElement e : c.getValues()) keys.append(' ').append(u(e.getName()));
            rec("order", "ops" + ops, "keys" + keys);
        }
        // Treeified bin: >= 8 colliding keys in one bucket of a table with capacity >= 64 (Java 8 TreeNode bins).
        NbtCompound t = new NbtCompound("");
        StringBuilder ops = new StringBuilder();
        for (int j = 0; j < 60; j++) { String key = "f" + j; t.putInt(key, j); ops.append(" p ").append(u(key)); }
        for (int j = 0; j < 12; j++) { String key = sameBucket(j); t.putInt(key, j); ops.append(" p ").append(u(key)); }
        StringBuilder keys = new StringBuilder();
        for (NbtElement e : t.getValues()) keys.append(' ').append(u(e.getName()));
        rec("treeorder", "ops" + ops, "keys" + keys);
    }

    /**
     * Fuzz of java.util.HashMap iteration order (the class NbtCompound uses), heavy on tree bins. Operations come
     * from java.util.Random(seed), which the Rust test regenerates bit-exactly, so only order hashes are stored:
     *   hmfuzz <seed> <FNV-1a 64 of the key order every 25 ops ...>
     */
    void hashMapFuzz() throws IOException {
        List<String> pool = new ArrayList<String>();
        for (int i = 0; i < 64; i++) {                                   // 64 keys with one String.hashCode
            StringBuilder sb = new StringBuilder();
            for (int k = 0; k < 6; k++) sb.append(((i >> k) & 1) == 0 ? "Aa" : "BB");
            pool.add(sb.toString());
        }
        for (int j = 0, found = 0; found < 80; j++) {                     // 80 keys in bucket 5 of a 64-table
            String key = "s" + j;
            int h = key.hashCode();
            h ^= (h >>> 16);
            if ((h & 63) == 5) { pool.add(key); found++; }
        }
        for (int i = 0; i < 40; i++) pool.add("k" + i);                   // ordinary keys
        for (long seed = 0; seed < 200; seed++) {
            Random r = new Random(seed);
            java.util.HashMap<String, Integer> m = new java.util.HashMap<String, Integer>();
            StringBuilder hashes = new StringBuilder();
            for (int step = 1; step <= 4000; step++) {
                int op = r.nextInt(20);
                String key = pool.get(r.nextInt(pool.size()));
                if (op < 12) m.put(key, step);
                else if (op < 19) m.remove(key);
                else if (r.nextInt(40) == 0) m.clear();
                else m.put(key, step);
                if (step % 25 == 0) hashes.append(" l:").append(orderHash(m));
            }
            rec("hmfuzz", "l:" + seed, "hashes" + hashes);
        }
    }

    /** FNV-1a 64 over the keys' UTF-16 units (low byte, high byte), each key followed by 0xFFFF. */
    static long orderHash(java.util.Map<String, Integer> m) {
        long h = 0xcbf29ce484222325L;
        for (String k : m.keySet()) {
            for (int i = 0; i <= k.length(); i++) {
                int u = i < k.length() ? k.charAt(i) : 0xFFFF;
                h ^= u & 0xff;
                h *= 0x100000001b3L;
                h ^= (u >>> 8) & 0xff;
                h *= 0x100000001b3L;
            }
        }
        return h;
    }

    /** Keys built from "Aa"/"BB" blocks: all share one String.hashCode. */
    private String collidingKey() {
        StringBuilder sb = new StringBuilder();
        int n = 1 + g.nextInt(4);
        for (int k = 0; k < n; k++) sb.append(g.nextBoolean() ? "Aa" : "BB");
        return sb.toString();
    }

    private static String sameBucket(int j) {
        StringBuilder sb = new StringBuilder();
        for (int k = 0; k < 4; k++) sb.append(((j >> k) & 1) == 0 ? "Aa" : "BB");
        return sb.toString();
    }

    /** GZIP (NbtIo.write) and zlib (DeflaterOutputStream, region chunks) bytes as produced by this JVM. */
    void compress() throws IOException {
        for (int k = 0; k < 80; k++) {
            NbtCompound c = compound("", 0);
            byte[] raw;
            try {
                raw = write(c);
            } catch (IOException e) {
                continue;
            }
            rec("gzip", x(raw), x(NbtIo.write(c)));
            rec("zlib", x(raw), x(deflate(raw)));
        }
        // Chunk-sized payloads with long runs (typical section data) and random bytes
        for (int k = 0; k < 6; k++) {
            byte[] raw = new byte[20000 + g.nextInt(80000)];
            for (int j = 0; j < raw.length; j++) raw[j] = (byte) (k % 2 == 0 ? (j / 300) % 7 : g.nextInt());
            rec("zlib", x(raw), x(deflate(raw)));
        }
    }

    // ------------------------------------------------------------------ lazy stream reads (how the game reads)

    /**
     * The game parses NBT directly from decompressing streams, so it never sees damage after the data it needs:
     *   chunks:    NbtIo.read(DataInputStream(BufferedInputStream(InflaterInputStream(ByteArrayInputStream))))
     *              (RegionFile.getChunkInputStream + AnvilChunkStorage.loadChunk)
     *   level.dat: NbtIo.readCompressed(stream) = DataInputStream(BufferedInputStream(GZIPInputStream(stream)))
     * Records "zread <data> <result>" and "gread <data> <result>"; result = re-serialized NBT or err:Class.
     */
    void streamRead() throws IOException {
        List<NbtCompound> payloads = new ArrayList<NbtCompound>();
        for (int size : new int[] {0, 40, 600, 3000, 9000, 20000, 70000}) {
            NbtCompound c = new NbtCompound("");
            c.putString("Name", "chunk");
            if (size > 0) {
                byte[] blocks = new byte[size];
                for (int j = 0; j < size; j++) blocks[j] = (byte) (size % 3 == 0 ? g.nextInt() : (j / 37) % 5);
                c.putByteArray("Blocks", blocks);
            }
            c.putInt("xPos", size);
            payloads.add(c);
        }
        for (NbtCompound c : payloads) {
            byte[] raw = write(c);
            byte[] z = deflate(raw);
            for (byte[] v : zlibVariants(z)) recRead("zread", v, false);
            byte[] gz = NbtIo.write(c);
            for (byte[] v : gzipVariants(gz)) recRead("gread", v, true);
        }
        for (byte[] v : new byte[][] {{}, {0}, {0x1f}, {0x1f, (byte) 0x8b}, {0x78}, {0x78, (byte) 0x9c}}) {
            recRead("zread", v, false);
            recRead("gread", v, true);
        }
    }

    private void recRead(String op, byte[] data, boolean gzip) throws IOException {
        String result;
        try {
            NbtCompound c = gzip ? NbtIo.readCompressed(new ByteArrayInputStream(data))
                    : NbtIo.read(new DataInputStream(new java.io.BufferedInputStream(
                            new java.util.zip.InflaterInputStream(new ByteArrayInputStream(data)))));
            result = x(write(c));
        } catch (Throwable t) {
            result = err(t);
        }
        rec(op, x(data), result);
    }

    private List<byte[]> zlibVariants(byte[] z) {
        List<byte[]> v = new ArrayList<byte[]>();
        int n = z.length;
        v.add(z);
        for (int k = 1; k <= 12 && k < n; k++) v.add(java.util.Arrays.copyOf(z, n - k));
        for (int cut : new int[] {2, 3, n / 4, n / 2, (3 * n) / 4, n - 20}) if (cut > 0 && cut < n) v.add(java.util.Arrays.copyOf(z, cut));
        for (int at : new int[] {0, 1, 2, 3, n / 3, n / 2, n - 9, n - 5, n - 4, n - 3, n - 2, n - 1}) {
            if (at < 0 || at >= n) continue;
            byte[] f = z.clone();
            f[at] ^= 0x55;
            v.add(f);
        }
        byte[] fdict = z.clone();                       // FDICT set, header check left invalid
        fdict[1] |= 0x20;
        v.add(fdict);
        byte[] fdictOk = new byte[n + 4];              // FDICT set with a valid check and a dictionary id
        fdictOk[0] = z[0];
        int flg = (z[1] & 0xe0) | 0x20;
        flg |= 31 - (((z[0] & 0xff) * 256 + flg) % 31);
        fdictOk[1] = (byte) flg;
        System.arraycopy(new byte[] {0, 0, 0, 1}, 0, fdictOk, 2, 4);
        System.arraycopy(z, 2, fdictOk, 6, n - 2);
        v.add(fdictOk);
        for (int extra : new int[] {1, 10, 100}) {
            byte[] t = java.util.Arrays.copyOf(z, n + extra);
            for (int j = n; j < t.length; j++) t[j] = (byte) g.nextInt();
            v.add(t);
        }
        return v;
    }

    private List<byte[]> gzipVariants(byte[] gz) {
        List<byte[]> v = new ArrayList<byte[]>();
        int n = gz.length;
        v.add(gz);
        for (int k = 1; k <= 12 && k < n; k++) v.add(java.util.Arrays.copyOf(gz, n - k));
        for (int cut : new int[] {1, 5, 9, 10, 11, n / 2, n - 20}) if (cut > 0 && cut < n) v.add(java.util.Arrays.copyOf(gz, cut));
        for (int at : new int[] {0, 1, 2, 3, 9, 10, n / 2, n - 8, n - 5, n - 4, n - 1}) {
            if (at < 0 || at >= n) continue;
            byte[] f = gz.clone();
            f[at] ^= 0x55;
            v.add(f);
        }
        for (int flag : new int[] {2, 4, 8, 16}) {      // FHCRC, FEXTRA, FNAME, FCOMMENT with plausible fields
            ByteArrayOutputStream b = new ByteArrayOutputStream();
            b.write(gz, 0, 3);
            b.write(flag);
            b.write(gz, 4, 6);
            if (flag == 4) { b.write(3); b.write(0); b.write(1); b.write(2); b.write(3); }
            if (flag == 8 || flag == 16) { b.write('n'); b.write('a'); b.write(0); }
            if (flag == 2) {
                java.util.zip.CRC32 crc = new java.util.zip.CRC32();
                crc.update(b.toByteArray());
                int c = (int) crc.getValue();
                b.write(c); b.write(c >> 8);
            }
            b.write(gz, 10, n - 10);
            v.add(b.toByteArray());
            byte[] bad = b.toByteArray();
            if (flag == 2) { bad[10] ^= 1; v.add(bad); }
        }
        for (int extra : new int[] {1, 5, 26, 27, 40}) {
            byte[] t = java.util.Arrays.copyOf(gz, n + extra);
            for (int j = n; j < t.length; j++) t[j] = (byte) g.nextInt();
            v.add(t);
        }
        byte[] two = java.util.Arrays.copyOf(gz, 2 * n);
        System.arraycopy(gz, 0, two, n, n);
        v.add(two);
        byte[] bareHeader = java.util.Arrays.copyOf(gz, n + 10);
        System.arraycopy(gz, 0, bareHeader, n, 10);
        v.add(bareHeader);
        byte[] headerEmpty = java.util.Arrays.copyOf(gz, n + 12);
        System.arraycopy(gz, 0, headerEmpty, n, 10);
        headerEmpty[n + 10] = 3;
        v.add(headerEmpty);
        return v;
    }

    static byte[] deflate(byte[] raw) throws IOException {
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        DeflaterOutputStream d = new DeflaterOutputStream(bos);
        d.write(raw);
        d.close();
        return bos.toByteArray();
    }

    // ------------------------------------------------------------------ region files

    /**
     * Scripted RegionFile sessions on a real file. Records:
     *   session <initial file bytes | none>
     *   w <x> <z> <data>           writeChunkData(x, z, data, data.length)
     *   r <x> <z> <result>         getChunkInputStream, fully read: decompressed bytes | null | err
     *   ctor <ok | err>            constructor outcome
     *   file <bytes>               final file, timestamp table (bytes 4096..8191) zeroed
     *   stamped <indexes>          chunk indexes whose save time is non-zero
     */
    void region(File tmp) throws Exception {
        // 1. Fresh file, many writes incl. growth, in-place rewrite, relocation, oversize drop, out-of-range.
        List<Object[]> script = new ArrayList<Object[]>();
        for (int k = 0; k < 60; k++) {
            int cx = g.nextInt(34) - 1, cz = g.nextInt(34) - 1;
            if (k % 4 == 0) { cx = g.nextInt(3); cz = g.nextInt(3); }
            int size;
            switch (k % 6) {
                case 0: size = 4096 * (1 + g.nextInt(3)) - 5; break;             // exact (size + 5) multiples
                case 1: size = g.nextInt(100); break;
                case 2: size = g.nextInt(20000); break;
                case 3: size = 4091; break;
                default: size = g.nextInt(9000);
            }
            if (k == 37) size = 1040379;                                          // needs 256 sectors: dropped
            script.add(new Object[] {cx, cz, zlibPayload(size)});
        }
        session(tmp, null, script, true);

        // 2. Existing files with odd lengths and corrupt headers.
        byte[] valid = sessionFile(tmp, null, script.subList(0, 20));
        session(tmp, valid, script.subList(20, 30), true);
        session(tmp, java.util.Arrays.copyOf(valid, valid.length + 100), script.subList(30, 34), true); // padding bug
        session(tmp, new byte[100], script.subList(0, 3), true);                                         // < 4096
        session(tmp, new byte[5000], script.subList(0, 3), true);                                        // 4096..8191
        session(tmp, new byte[8192], script.subList(0, 3), true);
        byte[] corrupt = valid.clone();
        putInt(corrupt, 0, 0x7fffff01);           // offset far beyond the file
        putInt(corrupt, 4, (3 << 8) | 200);       // count beyond the file
        putInt(corrupt, 8, 0xffffff02);           // negative offset
        putInt(corrupt, 12, (2 << 8) | 1);        // overlaps the header
        session(tmp, corrupt, script.subList(40, 44), false);
        byte[] corrupt2 = valid.clone();
        putInt(corrupt2, 16, 0x80000101);
        session(tmp, corrupt2, new ArrayList<Object[]>(), false);
        // Corrupt locations that survive the constructor (no negative sector): reads/writes run against them.
        byte[] corrupt3 = valid.clone();
        putInt(corrupt3, 0, 0x7fffff01);          // offset far beyond the file
        putInt(corrupt3, 4, (3 << 8) | 200);      // count beyond the file
        putInt(corrupt3, 12, (2 << 8) | 1);       // overlaps the header
        putInt(corrupt3, 20, (1 << 8) | 1);       // inside the location table
        session(tmp, corrupt3, script.subList(44, 52), true);
        // Damaged chunk headers: use the first occupied slot.
        int slot = 0;
        while (slot < 1024 && getInt(valid, slot * 4) == 0) slot++;
        byte[] badChunk = valid.clone();
        int off = slot < 1024 ? (getInt(valid, slot * 4) >> 8) * 4096 : 0;
        if (off <= 0) throw new IllegalStateException("no occupied chunk to damage");
        {
            putInt(badChunk, off, 0x7fffffff);    // length too large
            session(tmp, badChunk, new ArrayList<Object[]>(), false);
            badChunk = valid.clone();
            badChunk[off + 4] = 1;                // claims GZip
            session(tmp, badChunk, new ArrayList<Object[]>(), false);
            badChunk[off + 4] = 7;                // unknown compression
            session(tmp, badChunk, new ArrayList<Object[]>(), false);
            badChunk = java.util.Arrays.copyOf(valid, off + 100); // truncated chunk: short read
            session(tmp, badChunk, new ArrayList<Object[]>(), false);
        }
    }

    private byte[] zlibPayload(int size) throws IOException {
        // The container stores whatever bytes it is given; use real zlib data when small enough to read back.
        if (size < 30) {
            byte[] b = new byte[size];
            g.nextBytes(b);
            return b;
        }
        byte[] raw = new byte[size * 2];
        for (int j = 0; j < raw.length; j++) raw[j] = (byte) g.nextInt(j % 3 == 0 ? 256 : 4);
        byte[] z = deflate(raw);
        return java.util.Arrays.copyOf(z, Math.min(z.length, size)); // may truncate: that is fine for the container
    }

    private byte[] sessionFile(File tmp, byte[] initial, List<Object[]> script) throws Exception {
        session(null, tmp, initial, script, false, false);
        byte[] f = readFile(tmp);
        // Save times come from the wall clock; zero them so files reused as inputs are deterministic.
        for (int k = 4096; k < 8192 && k < f.length; k++) f[k] = 0;
        return f;
    }

    private void session(File tmp, byte[] initial, List<Object[]> script, boolean readBack) throws Exception {
        session(this, tmp, initial, script, readBack, true);
    }

    private static void session(NbtProbe p, File tmp, byte[] initial, List<Object[]> script, boolean readBack,
                                boolean record) throws Exception {
        tmp.delete();
        if (initial != null) {
            java.io.FileOutputStream fos = new java.io.FileOutputStream(tmp);
            fos.write(initial);
            fos.close();
        }
        if (record) p.rec("session", initial == null ? "none" : x(initial));
        RegionFile rf;
        try {
            rf = new RegionFile(tmp);
            if (record) p.rec("ctor", "ok");
        } catch (Throwable t) {
            if (record) p.rec("ctor", err(t));
            return;
        }
        for (Object[] w : script) {
            byte[] data = (byte[]) w[2];
            String res = "ok";
            try {
                // protected in the original (the game calls it from RegionFile's own ChunkBuffer)
                Names.method(RegionFile.class, "writeChunkData", int.class, int.class, byte[].class, int.class)
                        .invoke(rf, (Integer) w[0], (Integer) w[1], data, data.length);
            } catch (java.lang.reflect.InvocationTargetException t) {
                res = err(t.getCause());
            } catch (Throwable t) {
                res = err(t);
            }
            if (record) p.rec("w", "i:" + w[0], "i:" + w[1], x(data), res);
        }
        if (record) {
            for (int cz = -1; cz <= 32; cz++) {
                for (int cx = -1; cx <= 32; cx++) {
                    boolean edge = cx < 0 || cz < 0 || cx > 31 || cz > 31;
                    if (edge && (cx + cz) % 9 != 0) continue;
                    String res;
                    try {
                        DataInputStream in = rf.getChunkInputStream(cx, cz);
                        res = in == null ? "null" : x(readAll(in));
                    } catch (Throwable t) {
                        res = err(t);
                    }
                    if (!res.equals("null") || edge) p.rec("r", "i:" + cx, "i:" + cz, res);
                }
            }
        }
        rf.close();
        if (record) {
            byte[] f = readFile(tmp);
            StringBuilder stamped = new StringBuilder();
            if (f.length >= 8192) {
                for (int k = 0; k < 1024; k++) {
                    if (getInt(f, 4096 + k * 4) != 0) stamped.append(" i:").append(k);
                    for (int b = 0; b < 4; b++) f[4096 + k * 4 + b] = 0;
                }
            }
            p.rec("file", x(f));
            p.rec("stamped" + stamped);
        }
    }

    static byte[] readAll(InputStream in) throws IOException {
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        byte[] buf = new byte[8192];
        int n;
        while ((n = in.read(buf)) > 0) bos.write(buf, 0, n);
        return bos.toByteArray();
    }

    static byte[] readFile(File f) throws IOException {
        RandomAccessFile r = new RandomAccessFile(f, "r");
        byte[] b = new byte[(int) r.length()];
        r.readFully(b);
        r.close();
        return b;
    }

    static void putInt(byte[] b, int at, int v) {
        b[at] = (byte) (v >>> 24); b[at + 1] = (byte) (v >>> 16); b[at + 2] = (byte) (v >>> 8); b[at + 3] = (byte) v;
    }

    static int getInt(byte[] b, int at) {
        return (b[at] & 0xff) << 24 | (b[at + 1] & 0xff) << 16 | (b[at + 2] & 0xff) << 8 | (b[at + 3] & 0xff);
    }
}
