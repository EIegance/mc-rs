package oracle;

import java.io.File;
import java.io.Writer;
import java.util.Random;

/**
 * Suite "doubletostr" (parity gaps; no world): {@code Double.toString} and {@code Float.toString} of the JDK the oracle runs on
 * (JDK 8: {@code sun.misc.FloatingDecimal}), for a large deterministic sample, as raw bits and the string's ASCII bytes:
 * <pre>
 * dts d:&lt;bits&gt; x:&lt;ascii&gt;
 * fts f:&lt;bits&gt; x:&lt;ascii&gt;
 * </pre>
 * The sample: the specials (both zeros, NaNs with other payloads, infinities, MIN_VALUE, MIN_NORMAL, MAX_VALUE), every power of two
 * and of ten with the neighbours one and two ulps either side, the format switches (1e-3, 1e7: and the neighbours), integers and
 * their halves, x.5 ties and the other short decimals, 2^53 .. 2^63 boundaries, subnormals, and random bit patterns and random
 * decimals of every length (parsed from text, so the shortest representations come up often).
 */
public final class DoubletostrProbe {
    private static Writer out;

    private static void d(double v) throws Exception {
        long bits = Double.doubleToRawLongBits(v);
        out.write("dts d:" + Long.toHexString(bits) + " " + ServerProbe.hex(Double.toString(v).getBytes("US-ASCII")) + "\n");
    }

    private static void f(float v) throws Exception {
        int bits = Float.floatToRawIntBits(v);
        out.write("fts f:" + Integer.toHexString(bits) + " " + ServerProbe.hex(Float.toString(v).getBytes("US-ASCII")) + "\n");
    }

    /** The value, its negative, and the neighbours up to two ulps either side. */
    private static void around(double v) throws Exception {
        long b = Double.doubleToRawLongBits(v);
        for (int k = -2; k <= 2; k++) {
            double x = Double.longBitsToDouble(b + k);
            d(x);
            d(-x);
        }
    }

    private static void aroundF(float v) throws Exception {
        int b = Float.floatToRawIntBits(v);
        for (int k = -2; k <= 2; k++) {
            float x = Float.intBitsToFloat(b + k);
            f(x);
            f(-x);
        }
    }

    public static void main(String[] args) {
        try {
            run(args);
        } catch (Throwable t) {
            t.printStackTrace();
            System.exit(1);
        }
    }

    private static void run(String[] args) throws Exception {
        File golden = new File(args[0]).getAbsoluteFile();
        try (Writer w = ServerProbe.openGolden(golden)) {
            out = w;
            Random g = new Random(20261114L);
            // specials
            double[] sp = {0.0, -0.0, Double.NaN, Double.POSITIVE_INFINITY, Double.NEGATIVE_INFINITY, Double.MIN_VALUE, Double.MIN_NORMAL, Double.MAX_VALUE, 1.0, 10.0, 0.1, 0.5};
            for (double v : sp) d(v);
            d(Double.longBitsToDouble(0x7ff0000000000001L));
            d(Double.longBitsToDouble(0xfff8000000000000L));
            d(Double.longBitsToDouble(0x7fffffffffffffffL));
            around(Double.MIN_VALUE);
            around(Double.MIN_NORMAL);
            around(Double.MAX_VALUE);
            // powers of two and ten
            for (int k = -1074; k <= 1023; k++) around(Math.scalb(1.0, k));
            for (int k = -330; k <= 310; k++) around(Double.parseDouble("1e" + k));
            for (int k = -330; k <= 310; k++) {
                around(Double.parseDouble("5e" + k));
                around(Double.parseDouble("9.999999999999999e" + k));
                around(Double.parseDouble("1.5e" + k));
            }
            // the format switches
            double[] sw = {1e-3, 1e7, 9999999.0, 10000000.0, 0.001, 0.00099999999, 9999999.999999998, 1.0E-4, 0.0010000000000000002};
            for (double v : sw) around(v);
            // integers and halves
            for (int k = 0; k <= 3000; k++) {
                d(k);
                d(k + 0.5);
                d(k + 0.25);
                d(k + 0.125);
                d(-k - 0.5);
            }
            for (int k = 1; k < 64; k++) {
                long p = 1L << k;
                for (long dl = -3; dl <= 3; dl++) d((double) (p + dl));
            }
            for (int k = 0; k < 4000; k++) d(g.nextInt(100000000) + 0.5);
            // x.5 and other decimal ties in magnitudes, every digit count
            for (int digits = 1; digits <= 20; digits++) {
                for (int n = 0; n < 300; n++) {
                    StringBuilder sb = new StringBuilder();
                    sb.append(1 + g.nextInt(9));
                    for (int k = 1; k < digits; k++) sb.append((char) ('0' + g.nextInt(10)));
                    int e = g.nextInt(60) - 30;
                    double v = Double.parseDouble(sb + "e" + e);
                    d(v);
                    d(Double.parseDouble(sb + "5e" + e));
                    d(Double.parseDouble("0." + sb));
                }
            }
            // subnormals
            for (int k = 0; k < 6000; k++) {
                long fr = g.nextLong() >>> (1 + g.nextInt(60));
                fr &= 0xfffffffffffffL;
                d(Double.longBitsToDouble(fr));
                d(Double.longBitsToDouble(fr | 0x8000000000000000L));
            }
            // random bit patterns and random decimals
            for (int k = 0; k < 30000; k++) d(Double.longBitsToDouble(g.nextLong()));
            for (int k = 0; k < 20000; k++) {
                double v = g.nextDouble() * Math.pow(10.0, g.nextInt(40) - 20);
                d(v);
                d((float) v);
                d(Math.round(v * 1000.0) / 1000.0);
                d(g.nextGaussian() * Math.pow(10.0, g.nextInt(20) - 10));
            }
            // the sums the game prints (coordinates, velocities): small integers over powers of two and tenths
            for (int k = 0; k < 6000; k++) {
                d((g.nextInt(2000001) - 1000000) / 10.0);
                d((g.nextInt(2000001) - 1000000) / 1024.0);
                d(g.nextInt(60000000) - 30000000 + g.nextDouble());
            }

            // ---- floats
            float[] fsp = {0.0f, -0.0f, Float.NaN, Float.POSITIVE_INFINITY, Float.NEGATIVE_INFINITY, Float.MIN_VALUE, Float.MIN_NORMAL, Float.MAX_VALUE, 1.0f, 10.0f, 0.1f, 0.5f};
            for (float v : fsp) f(v);
            f(Float.intBitsToFloat(0x7f800001));
            f(Float.intBitsToFloat(0xffc00000));
            aroundF(Float.MIN_VALUE);
            aroundF(Float.MIN_NORMAL);
            aroundF(Float.MAX_VALUE);
            for (int k = -149; k <= 127; k++) aroundF(Math.scalb(1.0f, k));
            for (int k = -46; k <= 39; k++) {
                aroundF(Float.parseFloat("1e" + k));
                aroundF(Float.parseFloat("5e" + k));
                aroundF(Float.parseFloat("9.999999e" + k));
            }
            float[] fsw = {1e-3f, 1e7f, 9999999.0f, 10000000.0f, 1.0E-4f};
            for (float v : fsw) aroundF(v);
            for (int k = 0; k <= 3000; k++) {
                f(k);
                f(k + 0.5f);
                f(k + 0.25f);
                f(-k - 0.5f);
            }
            for (int k = 0; k < 6000; k++) f(Float.intBitsToFloat(g.nextInt()));
            for (int k = 0; k < 4000; k++) f(Float.intBitsToFloat(g.nextInt() >>> (1 + g.nextInt(30))));
            for (int digits = 1; digits <= 10; digits++) {
                for (int n = 0; n < 200; n++) {
                    StringBuilder sb = new StringBuilder();
                    sb.append(1 + g.nextInt(9));
                    for (int k = 1; k < digits; k++) sb.append((char) ('0' + g.nextInt(10)));
                    f(Float.parseFloat(sb + "e" + (g.nextInt(40) - 20)));
                }
            }
            for (int k = 0; k < 8000; k++) {
                f(g.nextFloat() * (float) Math.pow(10.0, g.nextInt(20) - 10));
                f((float) (g.nextInt(2000001) - 1000000) / 10.0f);
            }
        }
    }
}
