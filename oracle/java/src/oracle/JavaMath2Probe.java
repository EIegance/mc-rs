package oracle;

import java.io.IOException;
import java.io.Writer;
import java.util.Random;

/**
 * Golden data for java.lang.Math as THIS platform's JVM computes it (suite javamath2; D220 / D23x java_math). The
 * golden differs per platform (Windows: fdlibm results, Linux x86_64 HotSpot 8: x87 fsin / fcos below pi/4), so every
 * machine captures its own and the Rust test (mc-jvm/tests/oracle_java_math.rs) compares against the golden of the
 * platform it runs on.
 *
 * msin / mcos <x> <Math.sin / Math.cos(x)>        raw bits; dense below pi/4, around the pi/4 boundary, random, special
 * mpow2 <x> <Math.pow(x, 2.0)>                    the first 150 calls only (all interpreted, so JIT state cannot leak in)
 * mpowg <x> <y> <Math.pow(x, y)>                  the same for the 2^y of NoteBlock / the dragon's wings and a few more
 * mfrem <a> <b> <a % b> (float)                   NaN signs and infinities as well as finite pairs (no NaN % NaN, no signalling NaNs: they depend on the tier)
 * mdrem <a> <b> <a % b> (double)
 */
public final class JavaMath2Probe {

    private final Writer out;

    JavaMath2Probe(Writer out) {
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

    static String d(double v) { return String.format("d:%016x", Double.doubleToRawLongBits(v)); }
    static String f(float v) { return String.format("f:%08x", Float.floatToRawIntBits(v)); }

    private static double mSin(double v) { return Math.sin(v); }
    private static double mCos(double v) { return Math.cos(v); }
    private static double mPow2(double v) { return Math.pow(v, 2.0); }
    private static double mPowG(double v, double w) { return Math.pow(v, w); }
    private static float mFrem(float a, float b) { return a % b; }
    private static double mDrem(double a, double b) { return a % b; }

    private void trig(double x) throws IOException {
        rec("msin", d(x), d(mSin(x)));
        rec("mcos", d(x), d(mCos(x)));
    }

    /**
     * HotSpot's Math.sin / cos / % results depend on the compilation tier (Windows: the interpreter and C1 give fdlibm,
     * C2 an x87 value that differs on ~1 % of inputs; the NaN payload of NaN % NaN differs between the interpreter and
     * compiled code), so the records come from a child JVM running -Xint: the interpreter, the state in which the game
     * calls these at its rare sites. (Whether C1 / C2 agree is checked by hand with -XX:TieredStopAtLevel=1 and
     * -XX:-TieredCompilation: see D23x.)
     */
    void javaMath2() throws Exception {
        java.io.File tmp = java.io.File.createTempFile("javamath2", ".txt");
        try {
            String jbin = System.getProperty("java.home") + java.io.File.separator + "bin" + java.io.File.separator + "java";
            Process pr = new ProcessBuilder(jbin, "-Xint", "-cp", System.getProperty("java.class.path"),
                    "oracle.JavaMath2Probe", tmp.getPath()).inheritIO().start();
            if (pr.waitFor() != 0) throw new IOException("the -Xint child failed");
            out.write(new String(java.nio.file.Files.readAllBytes(tmp.toPath()), "US-ASCII"));
        } finally {
            tmp.delete();
        }
    }

    public static void main(String[] args) throws Exception {
        try (Writer w = new java.io.BufferedWriter(new java.io.OutputStreamWriter(new java.io.FileOutputStream(args[0]), "US-ASCII"))) {
            new JavaMath2Probe(w).generate();
        }
    }

    private void generate() throws IOException {
        // the pi/4 boundary (the double Math.PI / 4, its float, and the true value's neighbours), +- 70 ulps, both signs
        double[] centres = {Math.PI / 4, (double) (float) (Math.PI / 4), 0.7853981633974483, 0.78539816339744828, 0.785398163397448390,
                Math.PI / 2, Math.PI, 3 * Math.PI / 4, 1.0, 2.0, 1e-8, Math.pow(2, -27), Math.pow(2, -26), Math.pow(2, -28)};
        for (double c : centres) {
            for (double sign : new double[] {1.0, -1.0}) {
                double up = sign * c, down = sign * c;
                trig(up);
                for (int k = 0; k < 70; k++) {
                    up = Math.nextUp(up);
                    down = Math.nextAfter(down, 0.0);
                    trig(up);
                    trig(down);
                }
            }
        }
        // a long run of neighbours either side of the double pi/4, where the x87 / fdlibm boundary of HotSpot's trigfunc lies
        for (double sign : new double[] {1.0, -1.0}) {
            double up = sign * (Math.PI / 4), down = up;
            for (int k = 0; k < 1500; k++) {
                up = Math.nextUp(up);
                down = Math.nextDown(down);
                trig(up);
                trig(down);
            }
        }
        Random g = new Random(51L);
        for (int k = 0; k < 20000; k++) trig((g.nextDouble() - 0.5) * (Math.PI / 2));          // inside +-pi/4
        for (int k = 0; k < 10000; k++) trig((g.nextDouble() - 0.5) * 8.0);
        for (int k = 0; k < 4000; k++) trig((g.nextDouble() - 0.5) * 200.0);
        for (int k = 0; k < 4000; k++) trig(g.nextFloat() * 2.0 * 3.14159);                    // LargeOakTreeFeature angles
        for (int k = 0; k < 4000; k++) trig((double) (g.nextFloat() * 2.0f * 3.1415927f));      // entity yaw style
        for (int k = 0; k < 4000; k++) trig((double) (g.nextFloat() * 3.1415927f));             // celestial angle, cos(x * pi)
        for (int k = 0; k < 4000; k++) trig(Math.abs(g.nextInt(40) - g.nextInt(40)) + (g.nextBoolean() ? 0.5 : 0.0));
        for (int k = 0; k < 2000; k++) trig(Math.scalb(g.nextDouble() - 0.5, -g.nextInt(60)));  // tiny arguments
        for (int k = 0; k < 1000; k++) trig((g.nextDouble() - 0.5) * Math.pow(10, g.nextInt(25)));
        double[] special = {0.0, -0.0, Double.MIN_VALUE, -Double.MIN_VALUE, 1e-300, Double.MIN_NORMAL, Math.PI, -Math.PI, Math.PI / 2,
                1e6, -1e9, 1e22, Double.MAX_VALUE, -Double.MAX_VALUE, Double.POSITIVE_INFINITY, Double.NEGATIVE_INFINITY,
                Double.NaN, 3.14159, 6.28318, 100.0 * Math.PI, 1e15, 1e18};
        for (double x : special) trig(x);

        // pow, interpreted only: separate methods, fewer calls than the C1 invocation threshold
        Random p = new Random(52L);
        for (int k = 0; k < 150; k++) {
            double x = k % 3 == 0 ? p.nextDouble() * 20.0 : k % 3 == 1 ? (p.nextDouble() - 0.5) * 100.0 : p.nextFloat() * 2.0 * 3.14159;
            rec("mpow2", d(x), d(mPow2(x)));
        }
        for (int k = 0; k < 150; k++) {
            double x = 2.0, y;
            if (k <= 24) y = (k - 12) / 12.0;                                   // NoteBlock pitch exponents
            else if (k < 90) { y = (p.nextDouble() - 0.5) * 4.0; }              // EnderDragon wings 2^velocityY
            else { x = p.nextDouble() * 10.0; y = (p.nextDouble() - 0.5) * 6.0; }
            rec("mpowg", d(x), d(y), d(mPowG(x, y)));
        }

        // % on floats and doubles: invalid operations (NaN sign), NaN operands (payload), infinities, signed zeros
        float[] fs = {0.0f, -0.0f, 1.0f, -1.0f, 360.0f, -360.0f, 359.5f, 1e-30f, Float.MIN_VALUE, Float.MAX_VALUE, -Float.MAX_VALUE,
                Float.POSITIVE_INFINITY, Float.NEGATIVE_INFINITY, Float.NaN, Float.intBitsToFloat(0x7fc00001), Float.intBitsToFloat(0xffc00001)};
        for (float a : fs) for (float b : fs) if (!(a != a && b != b)) rec("mfrem", f(a), f(b), f(mFrem(a, b)));
        double[] ds = {0.0, -0.0, 1.0, -1.0, 360.0, -360.0, 359.5, 1e-300, Double.MIN_VALUE, Double.MAX_VALUE, -Double.MAX_VALUE,
                Double.POSITIVE_INFINITY, Double.NEGATIVE_INFINITY, Double.NaN, Double.longBitsToDouble(0x7ff8000000000001L),
                Double.longBitsToDouble(0xfff8000000000001L)};
        for (double a : ds) for (double b : ds) if (!(a != a && b != b)) rec("mdrem", d(a), d(b), d(mDrem(a, b)));
        Random r = new Random(53L);
        for (int k = 0; k < 400; k++) {
            float a = (r.nextFloat() - 0.5f) * 2000.0f, b = (r.nextFloat() - 0.5f) * 400.0f;
            rec("mfrem", f(a), f(b), f(mFrem(a, b)));
            double da = (r.nextDouble() - 0.5) * 2000.0, db = (r.nextDouble() - 0.5) * 400.0;
            rec("mdrem", d(da), d(db), d(mDrem(da, db)));
        }
    }
}
