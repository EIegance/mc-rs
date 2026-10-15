package oracle;

import java.io.BufferedWriter;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.OutputStreamWriter;
import java.io.Writer;
import java.util.Random;

import net.minecraft.util.math.MathHelper;
import net.minecraft.world.gen.noise.ImprovedNoise;
import net.minecraft.world.gen.noise.PerlinNoise;

/**
 * Golden-data probe. Runs the ORIGINAL game bytecode (the remapped "named" jar, proven instruction-identical to
 * Mojang's jar) and records inputs -> outputs for the Rust port's differential tests.
 *
 * Usage: Probe <outDir> [suite ...]   suites: random, math, sine, strictlog, noise, nbt, nbtorder, compress, region
 *
 * Golden format, one record per line:  <op> <value> <value> ...
 * Values are typed: i:<int decimal>, l:<long decimal>, z:<0|1>, f:<float raw bits, 8 hex>, d:<double raw bits, 16 hex>.
 * Raw bits make float comparisons exact, including NaN payloads and signed zeros.
 */
public final class Probe {

    private final Writer out;

    private Probe(Writer out) {
        this.out = out;
    }

    public static void main(String[] args) throws Exception {
        File dir = new File(args[0]);
        dir.mkdirs();
        String[] suites = args.length > 1 ? java.util.Arrays.copyOfRange(args, 1, args.length)
                : new String[] {"random", "math", "sine", "strictlog", "noise", "nbt", "nbtorder", "compress", "region", "streamread", "hmfuzz", "layers", "layerhash", "biomesrc", "terrain", "terrainbiomes", "blocks", "chunknbt", "javamath", "items", "decorators"};
        for (String suite : suites) {
            File f = new File(dir, suite + ".golden");
            Writer w = new BufferedWriter(new OutputStreamWriter(new FileOutputStream(f), "US-ASCII"), 1 << 16);
            try {
                Probe p = new Probe(w);
                if (suite.equals("random")) p.random();
                else if (suite.equals("math")) p.math();
                else if (suite.equals("sine")) p.sine();
                else if (suite.equals("strictlog")) p.strictLog();
                else if (suite.equals("noise")) p.noise();
                else if (suite.equals("layers")) p.layers();
                else if (suite.equals("layerhash")) p.layerHash();
                else if (suite.equals("biomesrc")) new TerrainProbe(w).biomeSource();
                else if (suite.equals("terrain")) new TerrainProbe(w).terrain();
                else if (suite.equals("terrainbiomes")) new TerrainProbe(w).terrainBiomes();
                else if (suite.equals("blocks")) new BlockProbe(w).blocks();
                else if (suite.equals("chunknbt")) new ChunkProbe(w).chunkNbt();
                else if (suite.equals("javamath")) p.javaMath();
                else if (suite.equals("javamath2")) new JavaMath2Probe(w).javaMath2();
                else if (suite.equals("items")) new ItemProbe(w).items();
                else if (suite.equals("decorators")) new DecoratorProbe(w).decorators();
                else if (suite.equals("packets")) new PacketProbe(w).packets();
                else if (suite.equals("nbt")) new NbtProbe(w, 11L).nbt();
                else if (suite.equals("nbtorder")) new NbtProbe(w, 12L).nbtOrder();
                else if (suite.equals("compress")) new NbtProbe(w, 13L).compress();
                else if (suite.equals("region")) new NbtProbe(w, 14L).region(new File(dir, "region.tmp"));
                else if (suite.equals("streamread")) new NbtProbe(w, 15L).streamRead();
                else if (suite.equals("hmfuzz")) new NbtProbe(w, 16L).hashMapFuzz();
                else throw new IllegalArgumentException("unknown suite " + suite);
            } finally {
                w.close();
            }
            System.out.println("wrote " + f);
        }
    }

    // ------------------------------------------------------------------ output helpers

    private void rec(String op, String... values) throws IOException {
        out.write(op);
        for (String v : values) {
            out.write(' ');
            out.write(v);
        }
        out.write('\n');
    }

    static String i(int v) { return "i:" + v; }
    static String l(long v) { return "l:" + v; }
    static String z(boolean v) { return v ? "z:1" : "z:0"; }
    static String f(float v) { return String.format("f:%08x", Float.floatToRawIntBits(v)); }
    static String d(double v) { return String.format("d:%016x", Double.doubleToRawLongBits(v)); }

    // ------------------------------------------------------------------ java.util.Random

    static final long[] SEEDS = {0L, 1L, -1L, 42L, 123456789L, -987654321L, 0x5DEECE66DL, Long.MIN_VALUE,
            Long.MAX_VALUE, 8124371L, 2147483647L, -2147483648L};
    static final int[] BOUNDS = {1, 2, 3, 5, 7, 10, 16, 17, 64, 100, 256, 1000, 1 << 24, (1 << 30) - 1, 1 << 30,
            (1 << 30) + 1, Integer.MAX_VALUE - 1, Integer.MAX_VALUE};

    /** Record "random <seed>" then every call as "<op> [arg] -> result". A meta-RNG picks the call mix. */
    private void random() throws IOException {
        Random meta = new Random(20131009L);
        for (long seed : SEEDS) {
            rec("seed", l(seed));
            Random r = new Random(seed);
            for (int n = 0; n < 2000; n++) {
                int op = meta.nextInt(10);
                switch (op) {
                    case 0: rec("nextInt", i(r.nextInt())); break;
                    case 1: {
                        int b = BOUNDS[meta.nextInt(BOUNDS.length)];
                        rec("nextIntN", i(b), i(r.nextInt(b)));
                        break;
                    }
                    case 2: {
                        int b = 1 + meta.nextInt(Integer.MAX_VALUE);
                        rec("nextIntN", i(b), i(r.nextInt(b)));
                        break;
                    }
                    case 3: rec("nextLong", l(r.nextLong())); break;
                    case 4: rec("nextFloat", f(r.nextFloat())); break;
                    case 5: rec("nextDouble", d(r.nextDouble())); break;
                    case 6: rec("nextBoolean", z(r.nextBoolean())); break;
                    case 7: rec("nextGaussian", d(r.nextGaussian())); break;
                    case 8: {
                        if (meta.nextInt(20) == 0) {
                            long s = meta.nextLong();
                            r.setSeed(s);
                            rec("setSeed", l(s));
                        } else {
                            rec("nextGaussian", d(r.nextGaussian()));
                        }
                        break;
                    }
                    default: {
                        byte[] bytes = new byte[meta.nextInt(9)];
                        r.nextBytes(bytes);
                        StringBuilder sb = new StringBuilder();
                        for (byte b : bytes) sb.append(String.format("%02x", b & 0xff));
                        rec("nextBytes", i(bytes.length), "x:" + sb);
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------------ MathHelper

    static final float[] SPECIAL_F = {0f, -0f, 1f, -1f, 0.5f, -0.5f, 0.49999997f, 1.5f, -1.5f, 2.5f, -2.5f,
            Float.MIN_VALUE, -Float.MIN_VALUE, Float.MAX_VALUE, -Float.MAX_VALUE, Float.NaN,
            Float.POSITIVE_INFINITY, Float.NEGATIVE_INFINITY, 1e9f, -1e9f, 2147483647f, -2147483648f, 3e10f,
            (float) Math.PI, -(float) Math.PI, 180f, -180f, 359.99997f, 360f, 540f, -540f, 1e-30f};
    static final double[] SPECIAL_D = {0d, -0d, 1d, -1d, 0.5, -0.5, 0.49999999999999994, 1.5, -1.5, 2.5, -2.5,
            Double.MIN_VALUE, -Double.MIN_VALUE, Double.MAX_VALUE, -Double.MAX_VALUE, Double.NaN,
            Double.POSITIVE_INFINITY, Double.NEGATIVE_INFINITY, 1e9, -1e9, 2147483647.0, 2147483648.0,
            -2147483648.0, -2147483649.0, 9.3e18, -9.3e18, -1024.0, -1024.5, -1025.0, 1e300, 180, -180, 540, -540};
    static final int[] SPECIAL_I = {0, 1, -1, 2, -2, 7, -7, 16, -16, 17, -17, Integer.MAX_VALUE, Integer.MIN_VALUE,
            Integer.MIN_VALUE + 1, 1000, -1000};

    private float[] floats(Random g) {
        float[] v = new float[SPECIAL_F.length + 3000];
        System.arraycopy(SPECIAL_F, 0, v, 0, SPECIAL_F.length);
        for (int k = SPECIAL_F.length; k < v.length; k++) {
            int kind = k % 3;
            v[k] = kind == 0 ? Float.intBitsToFloat(g.nextInt())            // any bit pattern
                    : kind == 1 ? (g.nextFloat() - 0.5f) * 2000f            // gameplay range
                    : (g.nextFloat() - 0.5f) * 1e8f;                         // large
        }
        return v;
    }

    private double[] doubles(Random g) {
        double[] v = new double[SPECIAL_D.length + 3000];
        System.arraycopy(SPECIAL_D, 0, v, 0, SPECIAL_D.length);
        for (int k = SPECIAL_D.length; k < v.length; k++) {
            int kind = k % 3;
            v[k] = kind == 0 ? Double.longBitsToDouble(g.nextLong())
                    : kind == 1 ? (g.nextDouble() - 0.5) * 60000000.0
                    : (g.nextDouble() - 0.5) * 2000.0;
        }
        return v;
    }

    private void math() throws IOException {
        Random g = new Random(1L);
        for (float x : floats(g)) {
            rec("sin", f(x), f(MathHelper.sin(x)));
            rec("cos", f(x), f(MathHelper.cos(x)));
            rec("sqrtF", f(x), f(MathHelper.sqrt(x)));
            rec("floorF", f(x), i(MathHelper.floor(x)));
            rec("absF", f(x), f(MathHelper.abs(x)));
            rec("ceilF", f(x), i(MathHelper.ceil(x)));
            rec("wrapDegreesF", f(x), f(MathHelper.wrapDegrees(x)));
            float lo = SPECIAL_F[g.nextInt(SPECIAL_F.length)], hi = (g.nextFloat() - 0.5f) * 100f;
            rec("clampF", f(x), f(lo), f(hi), f(MathHelper.clamp(x, lo, hi)));
        }
        for (double x : doubles(g)) {
            rec("sqrtD", d(x), f(MathHelper.sqrt(x)));
            rec("fastFloor", d(x), i(MathHelper.fastFloor(x)));
            rec("floorD", d(x), i(MathHelper.floor(x)));
            rec("lfloor", d(x), l(MathHelper.lfloor(x)));
            rec("ceilD", d(x), i(MathHelper.ceil(x)));
            rec("wrapDegreesD", d(x), d(MathHelper.wrapDegrees(x)));
            double y = SPECIAL_D[g.nextInt(SPECIAL_D.length)];
            rec("absMax", d(x), d(y), d(MathHelper.absMax(x, y)));
        }
        int[] ints = new int[SPECIAL_I.length + 3000];
        System.arraycopy(SPECIAL_I, 0, ints, 0, SPECIAL_I.length);
        for (int k = SPECIAL_I.length; k < ints.length; k++) ints[k] = k % 2 == 0 ? g.nextInt() : g.nextInt(2001) - 1000;
        for (int a : ints) {
            rec("absI", i(a), i(MathHelper.abs(a)));
            int lo = g.nextInt(200) - 100, hi = g.nextInt(200) - 100;
            rec("clampI", i(a), i(lo), i(hi), i(MathHelper.clamp(a, lo, hi)));
            int b = g.nextInt(64) + 1;
            if (g.nextInt(4) == 0) b = -b;
            rec("floorDiv", i(a), i(b), i(MathHelper.floorDiv(a, b)));
        }
        // Random-consuming helpers: record the RNG seed, the call, and the result.
        for (int k = 0; k < 2000; k++) {
            long seed = g.nextLong();
            int min = g.nextInt(200) - 100, max = g.nextInt(200) - 100;
            rec("nextIntRange", l(seed), i(min), i(max), i(MathHelper.nextInt(new Random(seed), min, max)));
            double dmin = (g.nextDouble() - 0.5) * 10, dmax = (g.nextDouble() - 0.5) * 10;
            rec("nextDoubleRange", l(seed), d(dmin), d(dmax), d(MathHelper.nextDouble(new Random(seed), dmin, dmax)));
        }
    }

    /** The full 65536-entry sine table (read reflectively: the only float[] field of MathHelper). */
    private void sine() throws IOException {
        for (int k = 0; k < 65536; k++) {
            rec("table", i(k), f(sineTableEntry(k)));
        }
    }

    private static float[] table;

    private static float sineTableEntry(int k) {
        if (table == null) {
            try {
                for (java.lang.reflect.Field fld : MathHelper.class.getDeclaredFields()) {
                    if (fld.getType() == float[].class) {
                        fld.setAccessible(true);
                        table = (float[]) fld.get(null);
                    }
                }
            } catch (IllegalAccessException e) {
                throw new RuntimeException(e);
            }
        }
        return table[k];
    }

    // ------------------------------------------------------------------ StrictMath.log

    /** StrictMath.log over special values and random bit patterns (half negative), raw bits in and out. */
    private void strictLog() throws IOException {
        Random g = new Random(3L);
        double[] specials = {0.0, -0.0, 1.0, -1.0, Double.MIN_VALUE, -Double.MIN_VALUE, Double.MAX_VALUE,
                Double.POSITIVE_INFINITY, Double.NEGATIVE_INFINITY, Double.NaN,
                Double.longBitsToDouble(0x7ff0000000000001L), Double.longBitsToDouble(0xfff0000000000001L),
                Double.longBitsToDouble(0x7ff8000000000123L), Double.longBitsToDouble(0x000fffffffffffffL),
                Math.E, 2.0, 0.5, 1e-300, 1e300, Math.nextUp(1.0), Math.nextDown(1.0)};
        for (double x : specials) rec("log", d(x), d(StrictMath.log(x)));
        for (int k = 0; k < 100000; k++) {
            double x;
            switch (k % 4) {
                case 0: x = Double.longBitsToDouble(g.nextLong()); break;          // anything, ~half negative
                case 1: x = Double.longBitsToDouble(g.nextLong() & 0x7fffffffffffffffL); break;
                case 2: x = 1.0 + (g.nextDouble() - 0.5) * 1e-5; break;            // |f| < 2^-20 branch
                default: x = Double.longBitsToDouble(g.nextLong() & 0x000fffffffffffffL); // subnormals
            }
            rec("log", d(x), d(StrictMath.log(x)));
        }
    }

    // ------------------------------------------------------------------ java.lang.Math (HotSpot intrinsics)

    private static double mSin(double v) { return Math.sin(v); }
    private static double mCos(double v) { return Math.cos(v); }
    private static double mPow2(double v) { return Math.pow(v, 2.0); }

    /**
     * java.lang.Math.sin / cos / pow(x, 2.0) as the game uses them (LargeOakTreeFeature). HotSpot intrinsics make
     * Math.sin/cos differ from StrictMath (fdlibm) by 1 ulp on ~0.1% of inputs, and WHICH inputs depends on JIT state
     * (non-deterministic across runs), so only deterministic facts are recorded:
     * jmath <n> <every |Math.sin - StrictMath.sin| <= 1 ulp> <same for cos> <every Math.pow(x, 2.0) == x * x>
     *   (checked interpreted and after JIT warm-up)
     * ssin / scos <x> <StrictMath result>  - the values the port reproduces (fdlibm)
     */
    private void javaMath() throws IOException {
        Random g = new Random(41L);
        double[] xs = new double[200000];
        for (int k = 0; k < xs.length; k++) {
            int kind = k % 4;
            xs[k] = kind == 0 ? g.nextFloat() * 2.0 * 3.14159               // makeBranches angles
                  : kind == 1 ? Math.abs(g.nextInt(40) - g.nextInt(40)) + (g.nextBoolean() ? 0.5 : 0.0)
                  : kind == 2 ? g.nextDouble() * 20.0
                  : (g.nextDouble() - 0.5) * 100.0;
        }
        boolean sinOk = true, cosOk = true, powOk = true;
        for (int phase = 0; phase < 3; phase++) {
            for (double x : xs) {
                sinOk &= Math.abs(mSin(x) - StrictMath.sin(x)) <= Math.ulp(StrictMath.sin(x));
                cosOk &= Math.abs(mCos(x) - StrictMath.cos(x)) <= Math.ulp(StrictMath.cos(x));
                powOk &= Double.doubleToRawLongBits(mPow2(x)) == Double.doubleToRawLongBits(x * x);
            }
        }
        rec("jmath", i(xs.length), z(sinOk), z(cosOk), z(powOk));
        for (int k = 0; k < 40000; k++) {
            double x = xs[k];
            rec("ssin", d(x), d(StrictMath.sin(x)));
            rec("scos", d(x), d(StrictMath.cos(x)));
        }
        // special values and large arguments (range reduction)
        double[] special = {0.0, -0.0, Double.MIN_VALUE, 1e-300, Math.PI, -Math.PI, Math.PI / 2, Math.PI / 4, 1e6, -1e9, 1e22,
                Double.MAX_VALUE, Double.POSITIVE_INFINITY, Double.NaN, 3.14159, 6.28318};
        for (double x : special) {
            rec("ssin", d(x), d(StrictMath.sin(x)));
            rec("scos", d(x), d(StrictMath.cos(x)));
        }
        // atan2 (projectile yaw / pitch): Math.atan2 vs StrictMath.atan2 over many pairs, then StrictMath values
        Random a = new Random(43L);
        double[][] pairs = new double[100000][];
        for (int k = 0; k < pairs.length; k++) {
            int kind = k % 3;
            pairs[k] = kind == 0 ? new double[]{a.nextGaussian(), a.nextGaussian()}
                     : kind == 1 ? new double[]{(a.nextDouble() - 0.5) * 3.0, (a.nextDouble() - 0.5) * 3.0}
                     : new double[]{(a.nextDouble() - 0.5) * 1e-3, (a.nextDouble() - 0.5) * 50.0};
        }
        boolean atanOk = true;
        for (int phase = 0; phase < 3; phase++)
            for (double[] q : pairs) atanOk &= Double.doubleToRawLongBits(Math.atan2(q[0], q[1])) == Double.doubleToRawLongBits(StrictMath.atan2(q[0], q[1]));
        rec("jatan2", z(atanOk));
        for (int k = 0; k < 30000; k++) rec("satan2", d(pairs[k][0]), d(pairs[k][1]), d(StrictMath.atan2(pairs[k][0], pairs[k][1])));
        double[] sp = {0.0, -0.0, 1.0, -1.0, Double.POSITIVE_INFINITY, Double.NEGATIVE_INFINITY, Double.NaN, 1e-310, 1e300, -1e300, 0.4375, 2.4375, 1.1875};
        for (double y : sp)
            for (double x : sp) rec("satan2", d(y), d(x), d(StrictMath.atan2(y, x)));
    }

    // ------------------------------------------------------------------ biome layers

    /**
     * Layer.init(seed, type) then getArea on the generation layer [0] (1/4 resolution) and the Voronoi layer [1]
     * (block resolution). Records: layers <seed> <typeIndex> <which> <x> <z> <sx> <sz> out <ids...>
     * typeIndex: 0 default, 1 largeBiomes, 2 default_1_1.
     */
    private void layers() throws IOException {
        Random g = new Random(9L);
        long[] seeds = {0L, 1L, -1L, 42L, 2005L, -7340940478316127287L, 3327780L};
        net.minecraft.world.gen.WorldGeneratorType[] types = {net.minecraft.world.gen.WorldGeneratorType.DEFAULT,
                net.minecraft.world.gen.WorldGeneratorType.LARGE_BIOMES,
                net.minecraft.world.gen.WorldGeneratorType.DEFAULT_1_1};
        for (long seed : seeds) {
            for (int t = 0; t < types.length; t++) {
                net.minecraft.world.biome.layer.Layer[] ls = net.minecraft.world.biome.layer.Layer.init(seed, types[t]);
                for (int q = 0; q < 10; q++) {
                    int which = q % 2;
                    int range = q < 6 ? 400 : (which == 0 ? 7500000 : 30000000);
                    int x = g.nextInt(2 * range) - range, z = g.nextInt(2 * range) - range;
                    if (q == 0) { x = -5; z = -5; }
                    int sx = 1 + g.nextInt(which == 0 ? 20 : 48), sz = 1 + g.nextInt(which == 0 ? 20 : 48);
                    int[] out = ls[which].getArea(x, z, sx, sz);
                    StringBuilder sb = new StringBuilder();
                    for (int k = 0; k < sx * sz; k++) sb.append(' ').append(i(out[k]));
                    rec("layers", l(seed), i(t), i(which), i(x), i(z), i(sx), i(sz), "out" + sb);
                    net.minecraft.world.biome.IntCache.next();
                }
            }
        }
    }

    /**
     * Broad coverage for the layer stack: 60 seeds x 3 types x 6 large areas, recorded as Arrays.hashCode plus a
     * histogram of ids 0..22. (Stale IntCache reuse is covered by layers(), which calls IntCache.next() after every
     * query: IntCache.get only hands out reused arrays after next(), and requests above maxSize clear the cache.)
     * Records: layerhash <seed> <typeIndex> <which> <x> <z> <sx> <sz> <hash> out <count of id 0> ... <count of id 22>
     */
    private void layerHash() throws IOException {
        Random g = new Random(10L);
        net.minecraft.world.gen.WorldGeneratorType[] types = {net.minecraft.world.gen.WorldGeneratorType.DEFAULT,
                net.minecraft.world.gen.WorldGeneratorType.LARGE_BIOMES,
                net.minecraft.world.gen.WorldGeneratorType.DEFAULT_1_1};
        for (int s = 0; s < 60; s++) {
            long seed = g.nextLong();
            for (int t = 0; t < types.length; t++) {
                net.minecraft.world.biome.layer.Layer[] ls = net.minecraft.world.biome.layer.Layer.init(seed, types[t]);
                for (int q = 0; q < 6; q++) {
                    int which = q % 2;
                    int range = q < 4 ? 20000 : 30000000;
                    int x = g.nextInt(2 * range) - range, z = g.nextInt(2 * range) - range;
                    if (which == 0) { x >>= 2; z >>= 2; }
                    int sx = 64 + g.nextInt(130), sz = 64 + g.nextInt(130);
                    int[] out = ls[which].getArea(x, z, sx, sz);
                    int[] hist = new int[23];
                    for (int k = 0; k < sx * sz; k++) hist[out[k]]++;
                    StringBuilder sb = new StringBuilder();
                    for (int c : hist) sb.append(' ').append(i(c));
                    rec("layerhash", l(seed), i(t), i(which), i(x), i(z), i(sx), i(sz),
                            i(java.util.Arrays.hashCode(java.util.Arrays.copyOf(out, sx * sz))), "out" + sb);
                }
                net.minecraft.world.biome.IntCache.next();
            }
        }
    }

    // ------------------------------------------------------------------ noise

    private void noise() throws IOException {
        Random g = new Random(7L);
        long[] seeds = {0L, 1L, -1L, 42L, 2005L, -7340940478316127287L};
        for (long seed : seeds) {
            ImprovedNoise n = new ImprovedNoise(new Random(seed));
            rec("improvedOffsets", l(seed), d(n.offsetX), d(n.offsetY), d(n.offsetZ));
            for (int q = 0; q < 12; q++) {
                int sx = 1 + g.nextInt(5), sy = q % 3 == 0 ? 1 : 1 + g.nextInt(9), sz = 1 + g.nextInt(5);
                double x = (g.nextDouble() - 0.5) * (q < 6 ? 400 : 4.0e7);
                double y = (g.nextDouble() - 0.5) * 400;
                double z = (g.nextDouble() - 0.5) * (q < 6 ? 400 : 4.0e7);
                double scx = g.nextDouble() * 2, scy = g.nextDouble() * 2, scz = g.nextDouble() * 2;
                double ns = 0.0625 * (1 + g.nextInt(16));
                double[] vals = new double[sx * sy * sz];
                for (int k = 0; k < vals.length; k++) vals[k] = g.nextInt(3) == 0 ? g.nextDouble() : 0.0;
                StringBuilder before = new StringBuilder();
                for (double v : vals) before.append(' ').append(d(v));
                n.add(vals, x, y, z, sx, sy, sz, scx, scy, scz, ns);
                StringBuilder after = new StringBuilder();
                for (double v : vals) after.append(' ').append(d(v));
                rec("improvedAdd", l(seed), d(x), d(y), d(z), i(sx), i(sy), i(sz), d(scx), d(scy), d(scz), d(ns),
                        "in" + before, "out" + after);
            }
            // Edge cases (adversarial review): huge/inf/NaN coordinates (floor saturation), y scales that alias the
            // y-cell cache, noise scale 0 (amp = inf).
            double[] edge = {Double.POSITIVE_INFINITY, Double.NEGATIVE_INFINITY, Double.NaN, 1e300, -1e300, 3e9,
                    -3e9, 1e19, -1e19, 2147483390.5, -2147483390.5};
            for (int q = 0; q < 24; q++) {
                int sx = 1 + g.nextInt(3), sy = q % 2 == 0 ? 1 : 2 + g.nextInt(6), sz = 1 + g.nextInt(3);
                double x = q < 12 ? edge[g.nextInt(edge.length)] : (g.nextDouble() - 0.5) * 400;
                double y = q % 3 == 0 ? edge[g.nextInt(edge.length)] : (g.nextDouble() - 0.5) * 400;
                double z = q % 4 == 0 ? edge[g.nextInt(edge.length)] : (g.nextDouble() - 0.5) * 400;
                double scx = g.nextDouble() * 2, scz = g.nextDouble() * 2;
                double scy = new double[] {256.0, 512.0, 768.0, g.nextDouble()}[q % 4];
                double ns = q % 5 == 0 ? 0.0 : 0.0625 * (1 + g.nextInt(16));
                double[] vals = new double[sx * sy * sz];
                StringBuilder before = new StringBuilder();
                for (double v : vals) before.append(' ').append(d(v));
                n.add(vals, x, y, z, sx, sy, sz, scx, scy, scz, ns);
                StringBuilder after = new StringBuilder();
                for (double v : vals) after.append(' ').append(d(v));
                rec("improvedAdd", l(seed), d(x), d(y), d(z), i(sx), i(sy), i(sz), d(scx), d(scy), d(scz), d(ns),
                        "in" + before, "out" + after);
            }
            for (int levels : new int[] {1, 4, 8, 10, 16}) {
                PerlinNoise p = new PerlinNoise(new Random(seed), levels);
                for (int q = 0; q < 6; q++) {
                    int x = g.nextInt(2000) - 1000, y = g.nextInt(64), z = g.nextInt(2000) - 1000;
                    if (q == 5) { x = 30000000 / 4 - g.nextInt(100); z = -30000000 / 4; }
                    int sx = 1 + g.nextInt(5), sy = 1 + g.nextInt(17), sz = 1 + g.nextInt(5);
                    double scx = 684.412 / (1 + g.nextInt(200)), scy = 684.412 / (1 + g.nextInt(200)), scz = scx;
                    double[] v3 = p.getRegion(null, x, y, z, sx, sy, sz, scx, scy, scz);
                    StringBuilder sb = new StringBuilder();
                    for (double v : v3) sb.append(' ').append(d(v));
                    rec("perlin3", l(seed), i(levels), i(x), i(y), i(z), i(sx), i(sy), i(sz), d(scx), d(scy), d(scz),
                            "out" + sb);
                    double[] v2 = p.getRegion(null, x, z, sx, sz, scx, scz, 0.5);
                    sb.setLength(0);
                    for (double v : v2) sb.append(' ').append(d(v));
                    rec("perlin2", l(seed), i(levels), i(x), i(z), i(sx), i(sz), d(scx), d(scz), "out" + sb);
                }
                // Extreme integer coordinates and scales: lfloor saturation, % 2^24 wrapping negative.
                int[] extremes = {Integer.MIN_VALUE, Integer.MAX_VALUE, 2000000000, -2000000000, 16777216, -16777217};
                for (int q = 0; q < 4; q++) {
                    int x = extremes[g.nextInt(extremes.length)], z = extremes[g.nextInt(extremes.length)];
                    double sc = new double[] {1e12, 684.412, 1.0, 1e-3}[q];
                    double[] v3 = p.getRegion(null, x, 0, z, 2, 3, 2, sc, sc, sc);
                    StringBuilder sb = new StringBuilder();
                    for (double v : v3) sb.append(' ').append(d(v));
                    rec("perlin3", l(seed), i(levels), i(x), i(0), i(z), i(2), i(3), i(2), d(sc), d(sc), d(sc),
                            "out" + sb);
                }
                // Buffer reuse: getRegion zeroes and reuses a non-null (here: longer, pre-filled) array.
                double[] buf = new double[2 * 2 * 2 + 5];
                StringBuilder in = new StringBuilder();
                for (int k = 0; k < buf.length; k++) {
                    buf[k] = g.nextDouble();
                    in.append(' ').append(d(buf[k]));
                }
                double[] reused = p.getRegion(buf, 13, 7, -9, 2, 2, 2, 8.5, 4.25, 8.5);
                StringBuilder sb = new StringBuilder();
                for (double v : reused) sb.append(' ').append(d(v));
                rec("perlin3reuse", l(seed), i(levels), "in" + in, "out" + sb);
            }
        }
    }
}
