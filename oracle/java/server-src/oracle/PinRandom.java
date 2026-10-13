package oracle;

import java.lang.reflect.Field;
import java.util.concurrent.atomic.AtomicLong;

/**
 * A {@link java.util.Random} that takes over the state of another one and can pin one bound of {@code nextInt(bound)} to a
 * value (D157): the draw is still made (the stream goes on as it would), but the result is the pinned value. It makes rare
 * rolls ({@code nextInt(7000) == 0}: an iron golem spawning in a village) happen at a chosen time. The port pins the same
 * way ({@code JavaRandom::pin_next_int}). Recorded as {@code wpin i:tick i:bound i:value} / {@code epin i:tick i:networkId
 * i:bound i:value} (bound 0: unpinned).
 */
final class PinRandom extends java.util.Random {
    int bound = 0;
    int value = 0;

    PinRandom(java.util.Random from) throws Exception {
        super(0);
        Field seed = java.util.Random.class.getDeclaredField("seed");
        seed.setAccessible(true);
        ((AtomicLong) seed.get(this)).set(((AtomicLong) seed.get(from)).get());
        Field g = java.util.Random.class.getDeclaredField("nextNextGaussian");
        g.setAccessible(true);
        g.setDouble(this, g.getDouble(from));
        Field h = java.util.Random.class.getDeclaredField("haveNextNextGaussian");
        h.setAccessible(true);
        h.setBoolean(this, h.getBoolean(from));
    }

    public int nextInt(int b) {
        int r = super.nextInt(b);
        return b == bound ? value : r;
    }

    /** Pins a bound on {@code world.random}. */
    static void world(Scenario.Ctx c, int bound, int value) throws Exception {
        if (!(c.world.random instanceof PinRandom)) c.world.random = new PinRandom(c.world.random);
        ((PinRandom) c.world.random).bound = bound;
        ((PinRandom) c.world.random).value = value;
        c.lines.add("wpin i:" + c.i + " i:" + bound + " i:" + value);
    }

    /** Pins a bound on an entity's own Random. */
    static void entity(Scenario.Ctx c, net.minecraft.entity.Entity e, int bound, int value) throws Exception {
        Field f = Names.field(net.minecraft.entity.Entity.class, "random");
        f.setAccessible(true);
        java.util.Random r = (java.util.Random) f.get(e);
        if (!(r instanceof PinRandom)) {
            r = new PinRandom(r);
            f.set(e, r);
        }
        ((PinRandom) r).bound = bound;
        ((PinRandom) r).value = value;
        c.lines.add("epin i:" + c.i + " i:" + e.networkId + " i:" + bound + " i:" + value);
    }
}
