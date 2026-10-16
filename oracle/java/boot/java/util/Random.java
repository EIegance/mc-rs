package java.util;

import java.util.concurrent.atomic.AtomicLong;

/**
 * Oracle replacement for java.util.Random, put on the probe JVM's boot class path (-Xbootclasspath/p) for the suites
 * that need entities' Randoms to be reproducible. A clean-room implementation of the algorithm the Random API documents
 * (48-bit LCG, multiplier 0x5DEECE66D, addend 11; nextInt(bound) with the power-of-two shortcut and the rejection
 * loop; nextLong / nextBoolean / nextFloat / nextDouble / nextGaussian as specified), so every seeded Random behaves
 * exactly as the JDK's. Mojang's code is not touched.
 *
 * The one difference: an unseeded new Random() made directly by the constructor of the class named by the system
 * property "oracle.entityClass" (the game's Entity: its "random" field initializer) gets the seed
 * oracleEntityRandoms++ instead of the time-based one, so every entity's Random is known in construction order. The
 * probe resets and reads the counter by reflection; the port counts entity constructions the same way.
 *
 * The Random behind Math.random() (made by java.lang.Math's holder class initializer) is kept in oracleMath, so the
 * probe can reseed it (D73); the port draws its own copy at every Math.random() call site.
 */
public class Random implements java.io.Serializable {
    static final long serialVersionUID = 3905348978240129619L;

    private final AtomicLong seed;

    private static final long multiplier = 0x5DEECE66DL;
    private static final long addend = 0xBL;
    private static final long mask = (1L << 48) - 1;
    private static final double DOUBLE_UNIT = 0x1.0p-53;

    private double nextNextGaussian;
    private boolean haveNextNextGaussian = false;

    /** Entity Randoms made so far (the next one's seed). */
    public static long oracleEntityRandoms = 0;
    private static volatile String entityClass;

    /** The Random behind Math.random(), once Math has made it. */
    public static Random oracleMath;
    private static boolean pickedMath;

    private static final AtomicLong seedUniquifier = new AtomicLong(8682522807148012L);

    private static long seedUniquifier() {
        for (;;) {
            long current = seedUniquifier.get();
            long next = current * 181783497276652981L;
            if (seedUniquifier.compareAndSet(current, next)) return next;
        }
    }

    private static long pickSeed() {
        try {
            if (entityClass == null) entityClass = System.getProperty("oracle.entityClass");
            String e = entityClass;
            StackTraceElement[] st = new Throwable().getStackTrace();
            // [0] pickSeed, [1] Random.<init>(), [2] the caller
            if (st.length > 2 && st[2].getClassName().equals("java.lang.Math$RandomNumberGeneratorHolder")) pickedMath = true;
            // /spreadplayers: its own new Random() (made in SpreadPlayersCommand.spreadPlayers) takes the seed the probe set
            if (st.length > 2) {
                String sc = System.getProperty("oracle.spreadClass");
                if (sc != null && st[2].getClassName().equals(sc)) {
                    String ss = System.getProperty("oracle.spreadSeed");
                    if (ss != null) return Long.parseLong(ss);
                }
            }
            if (e != null) {
                if (st.length > 2 && st[2].getMethodName().equals("<init>") && st[2].getClassName().equals(e)) {
                    synchronized (Random.class) {
                        return oracleEntityRandoms++;
                    }
                }
            }
        } catch (Throwable t) {
            // early in VM start-up: the ordinary seed
        }
        return seedUniquifier() ^ System.nanoTime();
    }

    public Random() {
        this(pickSeed());
        if (pickedMath) {
            pickedMath = false;
            oracleMath = this;
        }
    }

    public Random(long seed) {
        if (getClass() == Random.class) {
            this.seed = new AtomicLong(initialScramble(seed));
        } else {
            this.seed = new AtomicLong();
            setSeed(seed);
        }
    }

    private static long initialScramble(long seed) {
        return (seed ^ multiplier) & mask;
    }

    public synchronized void setSeed(long seed) {
        this.seed.set(initialScramble(seed));
        haveNextNextGaussian = false;
    }

    protected int next(int bits) {
        long oldseed, nextseed;
        AtomicLong seed = this.seed;
        do {
            oldseed = seed.get();
            nextseed = (oldseed * multiplier + addend) & mask;
        } while (!seed.compareAndSet(oldseed, nextseed));
        return (int) (nextseed >>> (48 - bits));
    }

    public void nextBytes(byte[] bytes) {
        for (int i = 0, len = bytes.length; i < len; )
            for (int rnd = nextInt(), n = Math.min(len - i, Integer.SIZE / Byte.SIZE); n-- > 0; rnd >>= Byte.SIZE)
                bytes[i++] = (byte) rnd;
    }

    public int nextInt() {
        return next(32);
    }

    public int nextInt(int bound) {
        if (bound <= 0) throw new IllegalArgumentException("bound must be positive");
        int r = next(31);
        int m = bound - 1;
        if ((bound & m) == 0) {
            r = (int) ((bound * (long) r) >> 31);
        } else {
            for (int u = r; u - (r = u % bound) + m < 0; u = next(31))
                ;
        }
        return r;
    }

    public long nextLong() {
        return ((long) (next(32)) << 32) + next(32);
    }

    public boolean nextBoolean() {
        return next(1) != 0;
    }

    public float nextFloat() {
        return next(24) / ((float) (1 << 24));
    }

    public double nextDouble() {
        return (((long) (next(26)) << 27) + next(27)) * DOUBLE_UNIT;
    }

    public synchronized double nextGaussian() {
        if (haveNextNextGaussian) {
            haveNextNextGaussian = false;
            return nextNextGaussian;
        } else {
            double v1, v2, s;
            do {
                v1 = 2 * nextDouble() - 1;
                v2 = 2 * nextDouble() - 1;
                s = v1 * v1 + v2 * v2;
            } while (s >= 1 || s == 0);
            double multiplier = StrictMath.sqrt(-2 * StrictMath.log(s) / s);
            nextNextGaussian = v2 * multiplier;
            haveNextNextGaussian = true;
            return v1 * multiplier;
        }
    }
}
